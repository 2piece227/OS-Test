//! Functions exported to JavaScript. One machine per wasm instance.

use crate::devices::{blk::Blk, gpu::Gpu, input, virtio::{Kind, Virtio}};
use crate::machine::*;

static mut MACHINE: Option<Box<Machine>> = None;

fn m() -> &'static mut Machine {
    // Safety: wasm is single threaded and JS never re-enters the module.
    unsafe { (*std::ptr::addr_of_mut!(MACHINE)).as_mut().expect("machine_new first") }
}

#[no_mangle]
pub extern "C" fn machine_new(ram_mb: u32, virtual_time: u32) {
    unsafe {
        *std::ptr::addr_of_mut!(MACHINE) = None;
        *std::ptr::addr_of_mut!(MACHINE) = Some(Machine::new(ram_mb as usize));
    }
    m().dev.clock.virt = virtual_time != 0;
}
#[no_mangle]
pub extern "C" fn ram_ptr() -> *mut u8 {
    m().ram
}
#[no_mangle]
pub extern "C" fn ram_size() -> usize {
    m().ram_size
}
#[no_mangle]
pub extern "C" fn set_reg(i: u32, v: u64) {
    if i == 32 {
        m().pc = v;
    } else if i > 0 && i < 32 {
        m().x[i as usize] = v;
    }
}
#[no_mangle]
pub extern "C" fn get_reg(i: u32) -> u64 {
    match i {
        0..=31 => m().x[i as usize],
        32 => m().pc,
        33 => m().icount,
        34 => m().mcause,
        35 => m().scause,
        36 => m().prv as u64,
        37 => m().mepc,
        38 => m().sepc,
        39 => m().stval,
        40 => m().mtval,
        41 => m().satp,
        _ => 0,
    }
}
#[no_mangle]
pub extern "C" fn run(budget: u32) -> u32 {
    m().run(budget as u64) as u32
}
/// Milliseconds until the next timer, for sleeping while idle.
#[no_mangle]
pub extern "C" fn idle_ms() -> f64 {
    let m = m();
    let (t, now) = (m.next_timer(), m.dev.clock.now(m.icount));
    if t == u64::MAX {
        return 1000.0;
    }
    t.saturating_sub(now) as f64 * 1e3 / TIMEBASE_HZ as f64
}
/// Virtual time only: jump to the next timer.
#[no_mangle]
pub extern "C" fn idle_skip() {
    let m = m();
    let (t, now) = (m.next_timer(), m.dev.clock.now(m.icount));
    if m.dev.clock.virt && t != u64::MAX && t > now {
        m.dev.clock.skew += t - now;
    }
}
#[no_mangle]
pub extern "C" fn set_epoch_ms(ms: f64) {
    let m = m();
    m.dev.rtc.epoch_ns = (ms * 1e6) as u64;
}
#[no_mangle]
pub extern "C" fn uart_put(b: u32) {
    m().dev.uart.rx.push_back(b as u8);
}
#[no_mangle]
pub extern "C" fn uart_out_ptr() -> *const u8 {
    m().dev.uart.tx.as_ptr()
}
#[no_mangle]
pub extern "C" fn uart_out_len() -> usize {
    m().dev.uart.tx.len()
}
#[no_mangle]
pub extern "C" fn uart_out_clear() {
    m().dev.uart.tx.clear();
}

/// Scratch memory for passing bytes from JS; valid until the next call.
static mut SCRATCH: Vec<u8> = Vec::new();
#[no_mangle]
pub extern "C" fn scratch(len: usize) -> *mut u8 {
    unsafe {
        let s = &mut *std::ptr::addr_of_mut!(SCRATCH);
        s.clear();
        s.resize(len, 0);
        s.as_mut_ptr()
    }
}
/// Writes the device tree to guest memory at `addr` and points the CPU at the
/// firmware. The boot arguments are the first `args_len` scratch bytes.
#[no_mangle]
pub extern "C" fn boot(entry: u64, dtb_addr: u64, args_len: usize, initrd: u64, initrd_len: u64) -> u32 {
    let m = m();
    let args = unsafe { &(&*std::ptr::addr_of!(SCRATCH))[..args_len] };
    let args = String::from_utf8_lossy(args);
    let rd = if initrd_len > 0 { Some((initrd, initrd + initrd_len)) } else { None };
    let dtb = crate::fdt::build(m.ram_size as u64, &args, rd);
    if !m.dma_write(dtb_addr, &dtb) {
        return 0;
    }
    m.pc = entry;
    m.x[10] = 0; // hart id
    m.x[11] = dtb_addr;
    dtb.len() as u32
}

const SLOT_BLK: usize = 0;
const SLOT_GPU: usize = 1;
const SLOT_KBD: usize = 2;
const SLOT_TAB: usize = 3;

fn blk() -> Option<&'static mut Blk> {
    match &mut m().dev.virtio[SLOT_BLK] {
        Some(Virtio { kind: Kind::Blk(b), .. }) => Some(b),
        _ => None,
    }
}
fn gpu() -> &'static mut Gpu {
    match &mut m().dev.virtio[SLOT_GPU] {
        Some(Virtio { kind: Kind::Gpu(g), .. }) => g,
        _ => unreachable!(),
    }
}

// --- disk
#[no_mangle]
pub extern "C" fn disk_new(size: f64, chunk: usize) {
    m().dev.virtio[SLOT_BLK] = Some(Virtio::new(Kind::Blk(Blk::new(size as u64, chunk))));
}
/// Next chunk the guest is waiting for, or -1.
#[no_mangle]
pub extern "C" fn disk_wanted() -> i32 {
    blk().and_then(|b| b.wanted.pop_front()).map_or(-1, |i| i as i32)
}
#[no_mangle]
pub extern "C" fn disk_has(i: usize) -> u32 {
    blk().is_some_and(|b| b.has(i)) as u32
}
/// Installs chunk `i` from the first `len` scratch bytes.
#[no_mangle]
pub extern "C" fn disk_put(i: usize, len: usize) {
    let s = unsafe { &(&*std::ptr::addr_of!(SCRATCH))[..len] };
    if let Some(b) = blk() {
        b.put(i, s);
        m().with_virtio(SLOT_BLK, |v, m| v.process(m, 0));
    }
}
#[no_mangle]
pub extern "C" fn disk_stat(which: u32) -> f64 {
    blk().map_or(0.0, |b| if which == 0 { b.stat_read } else { b.stat_written } as f64)
}

// --- input
fn send(slot: usize, ev: &[(u16, u16, u32)]) {
    m().with_virtio(slot, |v, m| {
        if !v.driver_ok() {
            return;
        }
        if let Kind::Input(i) = &mut v.kind {
            i.send(ev);
        }
        v.process(m, 0);
    });
}
/// `code` is a Linux key code; mouse buttons use 0x110 to 0x112.
#[no_mangle]
pub extern "C" fn input_key(code: u32, down: u32) {
    let slot = if code >= 0x110 { SLOT_TAB } else { SLOT_KBD };
    send(slot, &[input::key(code as u16, down != 0)]);
}
/// Coordinates are 0..=32767 over the whole screen.
#[no_mangle]
pub extern "C" fn input_move(x: u32, y: u32) {
    send(SLOT_TAB, &[input::abs(0, x), input::abs(1, y)]);
}
#[no_mangle]
pub extern "C" fn input_wheel(dx: i32, dy: i32) {
    let mut ev = Vec::new();
    if dx != 0 {
        ev.push(input::wheel(6, dx));
    }
    if dy != 0 {
        ev.push(input::wheel(8, dy));
    }
    if !ev.is_empty() {
        send(SLOT_TAB, &ev);
    }
}

// --- screen
#[no_mangle]
pub extern "C" fn gpu_set_mode(w: u32, h: u32) {
    let g = gpu();
    g.w = w;
    g.h = h;
}
/// 0: width, 1: height, 2..5: dirty x, y, w, h, 6: flush count,
/// 7: cursor serial, 8: cursor visible, 9: hot x, 10: hot y
#[no_mangle]
pub extern "C" fn gpu_info(i: u32) -> u32 {
    let g = gpu();
    match i {
        0 => g.size().0,
        1 => g.size().1,
        2 => g.dirty.x,
        3 => g.dirty.y,
        4 => g.dirty.w,
        5 => g.dirty.h,
        6 => g.flushes,
        7 => g.cursor_serial,
        8 => g.cursor_visible as u32,
        9 => g.cursor_hot.0,
        10 => g.cursor_hot.1,
        _ => 0,
    }
}
#[no_mangle]
pub extern "C" fn gpu_clear_dirty() {
    gpu().dirty = Default::default();
}
#[no_mangle]
pub extern "C" fn gpu_screen() -> *const u8 {
    gpu().screen.as_ptr()
}
#[no_mangle]
pub extern "C" fn gpu_cursor() -> *const u8 {
    gpu().cursor.as_ptr()
}
