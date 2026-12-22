//! Functions exported to JavaScript. One machine per wasm instance.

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
