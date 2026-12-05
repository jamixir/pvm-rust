use pvm_core::encoding::deblob;
use pvm_core::vm::gas_simulation::block_cost;
use serde_json::{from_str, Value};
use std::fs::{read_dir, read_to_string};
use std::path::Path;

fn cost_at(blob: &[u8], pc: usize) -> u32 {
    let d = deblob(blob).unwrap();
    block_cost(&d.program, &d.bitmask, pc)
}

#[test]
fn dependent_adds_cost_three() {
    // add_64 r7 = r8 + r9; add_64 r8 = r7 + r9; trap
    assert_eq!(cost_at(&[0, 0, 7, 200, 152, 7, 200, 151, 8, 0, 73], 0), 3);
}

#[test]
fn dependency_follows_the_masked_destination() {
    // add_64 r7 = r8 + r9, written as 0x17; add_64 r8 = r7 + r9; trap
    assert_eq!(cost_at(&[0, 0, 7, 200, 152, 0x17, 200, 151, 8, 0, 73], 0), 3);
}

#[test]
fn independent_adds_cost_two() {
    // add_64 r7 = r8 + r9; add_64 r8 = r8 + r9; trap
    assert_eq!(cost_at(&[0, 0, 7, 200, 152, 7, 200, 152, 8, 0, 73], 0), 2);
}

fn expected_costs(test: &Value) -> Vec<(usize, u32)> {
    match &test["block-gas-costs"] {
        Value::Array(list) => list.iter().map(|b| (b["pc"].as_u64().unwrap() as usize, b["cost"].as_u64().unwrap() as u32)).collect(),
        Value::Object(map) => map.iter().map(|(pc, cost)| (pc.parse().unwrap(), cost.as_u64().unwrap() as u32)).collect(),
        _ => Vec::new(),
    }
}

// GP #559: cmov reads its destination; these pinky vectors predate it
const CMOV_STALE: [usize; 9] = [11961, 12392, 12538, 17217, 17622, 17756, 18134, 19124, 19631];

// Sibling clone of https://github.com/koute/new-gas-cost-model at 0b9ef89
const VECTORS_DIR: &str = "../new-gas-cost-model";

#[test]
fn block_costs_match_reference_vectors() {
    let root = VECTORS_DIR;
    let mut checked = 0;
    let mut failures = Vec::new();
    for dir in ["tests/programs", "integration-tests"] {
        for file in read_dir(Path::new(&root).join(dir)).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let test: Value = from_str(&read_to_string(&path).unwrap()).unwrap();
            let blob: Vec<u8> = test["program"].as_array().unwrap().iter().map(|b| b.as_u64().unwrap() as u8).collect();
            let Ok(d) = deblob(&blob) else {
                failures.push(format!("{}: deblob failed", path.display()));
                continue;
            };
            let stale = |pc| path.ends_with("pinky.json") && CMOV_STALE.contains(&pc);
            for (pc, expected) in expected_costs(&test).into_iter().filter(|&(pc, _)| !stale(pc)) {
                checked += 1;
                let actual = block_cost(&d.program, &d.bitmask, pc);
                if actual != expected {
                    failures.push(format!("{} pc {pc}: expected {expected}, got {actual}", path.file_name().unwrap().to_string_lossy()));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{} of {checked} blocks differ:\n{}", failures.len(), failures.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
}
