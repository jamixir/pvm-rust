use pvm_core::{
    core::{Memory, Permission, Registers},
    encoding::deblob,
    vm::{ExecutionResult, Vm, VmContext, VmState},
};
use serde_json::Value;
use std::fs::{read_dir, read_to_string};
use std::path::Path;
use std::sync::Arc;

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

fn status(result: &ExecutionResult) -> &'static str {
    match result {
        ExecutionResult::Halt => "halt",
        ExecutionResult::Panic => "panic",
        ExecutionResult::OutOfGas => "out-of-gas",
        ExecutionResult::Fault { .. } => "page-fault",
        ExecutionResult::HostCall { .. } => "ecalli",
    }
}

// Runs the steps of one vector and returns the mismatches
fn run(test: &Value) -> Vec<String> {
    let d = deblob(&bytes(&test["program"])).unwrap();
    let Ok(context) = VmContext::new(d.program, d.bitmask, d.jump_table, None) else {
        // GP v0.8.0 v_blob: the last instruction must end a block. The vectors predate that rule
        // and expect these programs to run, so all we can check is that they are rejected.
        return Vec::new();
    };
    let state = VmState::new(Registers::default(), num(&test["initial-pc"]), test["initial-gas"].as_u64().unwrap());
    let mut vm = Vm::new(Arc::new(context), state, Some(Memory::default()));
    let mut maps = Vec::new();
    let mut result = None;
    let mut failures = Vec::new();

    for step in test["steps"].as_array().unwrap() {
        let memory = vm.memory.as_mut().unwrap();
        if let Some(map) = step.get("map") {
            let permission = if map["is-writable"].as_bool().unwrap() { Permission::ReadWrite } else { Permission::Read };
            maps.push((num(&map["address"]), num(&map["length"]), permission));
            memory.set_access(num(&map["address"]), num(&map["length"]), permission);
        }
        if let Some(write) = step.get("write") {
            let (address, contents) = (num(&write["address"]), bytes(&write["contents"]));
            memory.set_access(address, contents.len(), Permission::ReadWrite);
            memory.write(address, &contents).unwrap();
            for &(address, length, permission) in &maps {
                memory.set_access(address, length, permission);
            }
        }
        if let Some(set_reg) = step.get("set-reg") {
            vm.state.registers.set(num(&set_reg["reg"]), set_reg["value"].as_u64().unwrap());
        }
        if step.get("run").is_some() {
            if matches!(result, Some(ExecutionResult::HostCall { .. })) {
                // Psi_H: the caller moves pc past the ecalli
                vm.state.pc = vm.context.bitmask.next_instruction(vm.state.pc);
            }
            result = Some(vm.execute());
        }
        if let Some(expected) = step.get("assert") {
            let result = result.as_ref().unwrap();
            let mut check = |what: &str, expected: String, actual: String| {
                if expected != actual {
                    failures.push(format!("{what}: expected {expected}, got {actual}"));
                }
            };
            check("status", expected["status"].as_str().unwrap().into(), status(result).into());
            let gas = vm.state.initial_gas.saturating_sub(vm.state.spent_gas);
            check("gas", expected["gas"].to_string(), gas.to_string());
            let regs: Vec<u64> = (0..13).map(|r| vm.state.registers.get(r)).collect();
            check("regs", expected["regs"].to_string(), format!("{regs:?}").replace(' ', ""));
            // GP sets pc to 0 on halt and panic; the vectors keep the exit pc
            if !matches!(result, ExecutionResult::Halt | ExecutionResult::Panic) {
                check("pc", expected["pc"].to_string(), vm.state.pc.to_string());
            }
            if let ExecutionResult::Fault { page } = result {
                check("fault address", expected["page-fault-address"].to_string(), page.to_string());
            }
            if let ExecutionResult::HostCall { call_id } = result {
                check("host call", expected["hostcall"].to_string(), call_id.to_string());
            }
            for entry in expected["memory"].as_array().unwrap() {
                let contents = bytes(&entry["contents"]);
                let actual = vm.memory.as_ref().unwrap().read(num(&entry["address"]), contents.len()).map(<[u8]>::to_vec);
                check("memory", format!("{contents:?}"), format!("{:?}", actual.unwrap_or_default()));
            }
        }
    }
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
