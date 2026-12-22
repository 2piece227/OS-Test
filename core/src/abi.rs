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
