//! RISC-V (RV64GC) machine emulator core.

pub mod decode;
pub mod devices;
pub mod exec;
pub mod fdt;
pub mod fpu;
pub mod machine;
pub mod mmu;

#[cfg(target_arch = "wasm32")]
mod abi;
