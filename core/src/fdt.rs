//! Flattened device tree describing the machine to firmware and kernel.

use crate::devices::*;
use crate::machine::{RAM_BASE, TIMEBASE_HZ};

struct Fdt {
    body: Vec<u8>,
    strings: Vec<u8>,
}

impl Fdt {
    fn u32(&mut self, v: u32) {
        self.body.extend_from_slice(&v.to_be_bytes());
    }
    fn pad(&mut self) {
        while self.body.len() % 4 != 0 {
            self.body.push(0);
        }
    }
    fn begin(&mut self, name: &str) {
        self.u32(1);
        self.body.extend_from_slice(name.as_bytes());
        self.body.push(0);
        self.pad();
    }
    fn end(&mut self) {
        self.u32(2);
    }
    fn prop(&mut self, name: &str, data: &[u8]) {
        let key = [name.as_bytes(), &[0]].concat();
        let off = match self.strings.windows(key.len()).position(|w| w == key) {
            Some(o) => o,
            None => {
                self.strings.extend_from_slice(&key);
                self.strings.len() - key.len()
            }
        };
        self.u32(3);
        self.u32(data.len() as u32);
        self.u32(off as u32);
        self.body.extend_from_slice(data);
        self.pad();
    }
    fn cells(&mut self, name: &str, v: &[u32]) {
        let b: Vec<u8> = v.iter().flat_map(|c| c.to_be_bytes()).collect();
        self.prop(name, &b);
    }
    /// One or more NUL-terminated strings; separate them with '\0'.
    fn text(&mut self, name: &str, v: &str) {
        self.prop(name, &[v.as_bytes(), &[0]].concat());
    }
    fn flag(&mut self, name: &str) {
        self.prop(name, &[]);
    }
    fn reg(&mut self, base: u64, size: u64) {
        self.cells("reg", &[(base >> 32) as u32, base as u32, (size >> 32) as u32, size as u32]);
    }
}

const CPU_INTC: u32 = 1;
const PLIC_PH: u32 = 2;
const SYSCON_PH: u32 = 3;

pub fn build(ram_size: u64, bootargs: &str, initrd: Option<(u64, u64)>) -> Vec<u8> {
    let mut f = Fdt { body: Vec::new(), strings: Vec::new() };
    f.begin("");
    f.cells("#address-cells", &[2]);
    f.cells("#size-cells", &[2]);
    f.text("compatible", "rvweb,machine");
    f.text("model", "rvweb RISC-V web computer");

    f.begin("chosen");
    f.text("bootargs", bootargs);
    f.text("stdout-path", "/soc/serial@10000000");
    if let Some((a, b)) = initrd {
        f.cells("linux,initrd-start", &[(a >> 32) as u32, a as u32]);
        f.cells("linux,initrd-end", &[(b >> 32) as u32, b as u32]);
    }
    f.end();

    f.begin("memory@80000000");
    f.text("device_type", "memory");
    f.reg(RAM_BASE, ram_size);
    f.end();

    f.begin("cpus");
    f.cells("#address-cells", &[1]);
    f.cells("#size-cells", &[0]);
    f.cells("timebase-frequency", &[TIMEBASE_HZ as u32]);
    f.begin("cpu@0");
    f.text("device_type", "cpu");
    f.cells("reg", &[0]);
    f.text("status", "okay");
    f.text("compatible", "riscv");
    f.text("riscv,isa", "rv64imafdc_zicntr_zicsr_zifencei_sstc");
    f.text("riscv,isa-base", "rv64i");
    f.text(
        "riscv,isa-extensions",
        "i\0m\0a\0f\0d\0c\0zicntr\0zicsr\0zifencei\0sstc",
    );
    f.text("mmu-type", "riscv,sv39");
    f.begin("interrupt-controller");
    f.cells("#interrupt-cells", &[1]);
    f.flag("interrupt-controller");
    f.text("compatible", "riscv,cpu-intc");
    f.cells("phandle", &[CPU_INTC]);
    f.end();
    f.end();
    f.end();

    f.begin("soc");
    f.cells("#address-cells", &[2]);
    f.cells("#size-cells", &[2]);
    f.text("compatible", "simple-bus");
    f.flag("ranges");

    f.begin("test@100000");
    f.text("compatible", "sifive,test1\0sifive,test0\0syscon");
    f.reg(SYSCON, 0x1000);
    f.cells("phandle", &[SYSCON_PH]);
    f.end();

    f.begin("rtc@101000");
    f.text("compatible", "google,goldfish-rtc");
    f.reg(RTC, 0x1000);
    f.cells("interrupt-parent", &[PLIC_PH]);
    f.cells("interrupts", &[IRQ_RTC]);
    f.end();

    f.begin("clint@2000000");
    f.text("compatible", "sifive,clint0\0riscv,clint0");
    f.reg(CLINT, 0x1_0000);
    f.cells("interrupts-extended", &[CPU_INTC, 3, CPU_INTC, 7]);
    f.end();

    f.begin("plic@c000000");
    f.text("compatible", "sifive,plic-1.0.0\0riscv,plic0");
    f.reg(PLIC, 0x60_0000);
    f.cells("#interrupt-cells", &[1]);
    f.cells("#address-cells", &[0]);
    f.flag("interrupt-controller");
    f.cells("interrupts-extended", &[CPU_INTC, 11, CPU_INTC, 9]);
    f.cells("riscv,ndev", &[31]);
    f.cells("phandle", &[PLIC_PH]);
    f.end();

    f.begin("serial@10000000");
    f.text("compatible", "ns16550a");
    f.reg(UART, 0x100);
    f.cells("clock-frequency", &[3_686_400]);
    f.cells("interrupt-parent", &[PLIC_PH]);
    f.cells("interrupts", &[IRQ_UART]);
    f.end();

    for i in 0..VIRTIO_SLOTS {
        let base = VIRTIO + 0x1000 * i as u64;
        f.begin(&format!("virtio_mmio@{base:x}"));
        f.text("compatible", "virtio,mmio");
        f.reg(base, 0x1000);
        f.cells("interrupt-parent", &[PLIC_PH]);
        f.cells("interrupts", &[IRQ_VIRTIO + i as u32]);
        f.end();
    }
    f.end();

    for (name, value) in [("poweroff", 0x5555), ("reboot", 0x7777)] {
        f.begin(name);
        f.text("compatible", &format!("syscon-{name}"));
        f.cells("regmap", &[SYSCON_PH]);
        f.cells("offset", &[0]);
        f.cells("value", &[value]);
        f.end();
    }
    f.end();
    f.u32(9);

    // header (40 bytes), empty reservation map (16), structure, strings
    let (st, sl) = (56, f.body.len());
    let so = st + sl;
    let total = so + f.strings.len();
    let mut out = Vec::with_capacity(total);
    for v in [0xd00d_feed, total, st, so, 40, 17, 16, 0, f.strings.len(), sl] {
        out.extend_from_slice(&(v as u32).to_be_bytes());
    }
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&f.body);
    out.extend_from_slice(&f.strings);
    out
}
