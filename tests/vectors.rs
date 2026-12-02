// Runs every vector through the C interface (include/pvm.h)
use pvm_core::ffi::*;
use pvm_core::Vm;
use serde_json::Value;
use std::fs::{read_dir, read_to_string};
use std::path::Path;
use std::ptr::null_mut;

// Sibling clone of https://github.com/koute/new-gas-cost-model at 0b9ef89
const VECTORS_DIR: &str = "../new-gas-cost-model/tests/programs";

// Where GP v0.8.0 and the vectors disagree, we follow GP.
// inst_fallthrough: the fallthrough is the last instruction, so it panics (A.20) instead of
// entering a block past the end of the code, and the vector charges for that block.
const GP_DIFFERS: [&str; 1] = ["inst_fallthrough.json"];

fn bytes(value: &Value) -> Vec<u8> {
    value.as_array().unwrap().iter().map(|b| b.as_u64().unwrap() as u8).collect()
}

fn num(value: &Value) -> usize {
    value.as_u64().unwrap() as usize
}

fn status(reason: u32) -> &'static str {
    match reason {
        PVM_EXIT_HALT => "halt",
        PVM_EXIT_PANIC => "panic",
        PVM_EXIT_OOG => "out-of-gas",
        PVM_EXIT_FAULT => "page-fault",
        _ => "ecalli",
    }
}

// Bytes addr..addr+len rounded out to whole pages, as Memory::set_access rounds
fn set_access(vm: *mut Vm, addr: u64, len: u64, mode: u32) {
    let page = addr / 4096;
    assert_eq!(unsafe { pvm_set_access(vm, page, (addr + len).div_ceil(4096) - page, mode) }, PVM_OK);
}

// Runs the steps of one vector and returns the mismatches
fn run(test: &Value) -> Vec<String> {
    let blob = bytes(&test["program"]);
    let mut vm = null_mut();
    let status_new = unsafe { pvm_new(blob.as_ptr(), blob.len() as u64, test["initial-pc"].as_u64().unwrap(), &mut vm) };
    if status_new != PVM_OK {
        return vec![format!("pvm_new returned {status_new}")];
    }
    unsafe { pvm_gas_set(vm, test["initial-gas"].as_u64().unwrap()) };
    let mut maps = Vec::new();
    let mut result: Option<(u32, u64)> = None;
    let mut failures = Vec::new();

    for step in test["steps"].as_array().unwrap() {
        if let Some(map) = step.get("map") {
            let mode = if map["is-writable"].as_bool().unwrap() { PVM_ACCESS_READ_WRITE } else { PVM_ACCESS_READ };
            maps.push((map["address"].as_u64().unwrap(), map["length"].as_u64().unwrap(), mode));
            set_access(vm, map["address"].as_u64().unwrap(), map["length"].as_u64().unwrap(), mode);
        }
        if let Some(write) = step.get("write") {
            let (address, contents) = (write["address"].as_u64().unwrap(), bytes(&write["contents"]));
            set_access(vm, address, contents.len() as u64, PVM_ACCESS_READ_WRITE);
            assert_eq!(unsafe { pvm_write(vm, address, contents.as_ptr(), contents.len() as u64) }, PVM_OK);
            for &(address, length, mode) in &maps {
                set_access(vm, address, length, mode);
            }
        }
        if let Some(set_reg) = step.get("set-reg") {
            let mut regs = [0u64; 13];
            unsafe { pvm_registers_get(vm, &mut regs) };
            regs[num(&set_reg["reg"])] = set_reg["value"].as_u64().unwrap();
            unsafe { pvm_registers_set(vm, &regs) };
        }
        if step.get("run").is_some() {
            if matches!(result, Some((PVM_EXIT_HOST, _))) {
                // Psi_H: the caller moves pc past the ecalli
                let mut regs = [0u64; 13];
                unsafe { pvm_registers_get(vm, &mut regs) };
                assert_eq!(unsafe { pvm_host_return(vm, pvm_gas_get(vm), &regs) }, PVM_OK);
            }
            let (mut reason, mut arg) = (0, 0);
            assert_eq!(unsafe { pvm_run(vm, &mut reason, &mut arg) }, PVM_OK);
            result = Some((reason, arg));
        }
        if let Some(expected) = step.get("assert") {
            let (reason, arg) = result.unwrap();
            let mut check = |what: &str, expected: String, actual: String| {
                if expected != actual {
                    failures.push(format!("{what}: expected {expected}, got {actual}"));
                }
            };
            check("status", expected["status"].as_str().unwrap().into(), status(reason).into());
            let mut regs = [0u64; 13];
            let (gas, pc) = unsafe { (pvm_gas_get(vm), pvm_pc_get(vm)) };
            unsafe { pvm_registers_get(vm, &mut regs) };
            check("gas", expected["gas"].to_string(), gas.to_string());
            check("regs", expected["regs"].to_string(), format!("{regs:?}").replace(' ', ""));
            // GP sets pc to 0 on halt and panic; the vectors keep the exit pc
            if !matches!(reason, PVM_EXIT_HALT | PVM_EXIT_PANIC) {
                check("pc", expected["pc"].to_string(), pc.to_string());
            }
            if reason == PVM_EXIT_FAULT {
                check("fault address", expected["page-fault-address"].to_string(), arg.to_string());
            }
            if reason == PVM_EXIT_HOST {
                check("host call", expected["hostcall"].to_string(), arg.to_string());
            }
            for entry in expected["memory"].as_array().unwrap() {
                let contents = bytes(&entry["contents"]);
                let mut actual = vec![0u8; contents.len()];
                let status = unsafe { pvm_read(vm, entry["address"].as_u64().unwrap(), actual.as_mut_ptr(), actual.len() as u64) };
                if status != PVM_OK {
                    actual.clear();
                }
                check("memory", format!("{contents:?}"), format!("{actual:?}"));
            }
        }
    }
    unsafe { pvm_free(vm) };
    failures
}

#[test]
fn vectors_match() {
    let (mut checked, mut failures) = (0, Vec::new());
    for file in read_dir(Path::new(VECTORS_DIR)).expect("clone new-gas-cost-model next to pvm-rust") {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".json") || GP_DIFFERS.contains(&name.as_str()) {
            continue;
        }
        checked += 1;
        let test: Value = serde_json::from_str(&read_to_string(&path).unwrap()).unwrap();
        failures.extend(run(&test).into_iter().map(|failure| format!("{name}: {failure}")));
    }
    assert!(failures.is_empty(), "{} failures in {checked} vectors:\n{}", failures.len(), failures.join("\n"));
}
