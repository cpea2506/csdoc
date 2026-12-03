//! Recorded console output of generated examples, shown the way Microsoft's snippets show it:
//!
//! ```text
//! // The example displays the following output:
//! //       line one
//! //       line two
//! ```
//!
//! csdoc never runs code at build time. `tools/example-runner` compiles and runs the blocks once
//! and stores what they printed in `data/example-outputs.jsonl`, keyed by a hash of the exact
//! code. If the generator or the upstream docs change a block, its hash changes and the block
//! shows no output. It never shows output that is out of date.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

const RECORDED: &str = include_str!("../data/example-outputs.jsonl");

/// FNV-1a, 64 bit, of a block of example code.
pub fn code_hash(code: &str) -> String {
    hash_bytes(code.as_bytes())
}

/// FNV-1a, 64 bit. Hand-rolled because `DefaultHasher` is not stable across Rust versions.
pub fn hash_bytes(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;

    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }

    format!("{hash:016x}")
}

fn table() -> &'static HashMap<String, String> {
    static TABLE: OnceLock<HashMap<String, String>> = OnceLock::new();
    TABLE.get_or_init(|| {
        RECORDED
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter_map(|v| Some((v["h"].as_str()?.to_string(), v["o"].as_str()?.to_string())))
            .collect()
    })
}

/// Comment lines for recorded `output`, in Microsoft's layout.
pub fn comment(output: &str) -> String {
    let mut text = String::from("// The example displays the following output:");

    for line in output.lines() {
        text.push_str("\n//");

        if !line.trim().is_empty() {
            text.push_str("       ");
            text.push_str(line.trim_end());
        }
    }

    text
}

pub fn has_output(full: &str) -> bool {
    table().contains_key(&code_hash(full))
}

/// The displayed code with its recorded output appended, if there is one.
/// `full` is the whole block (hash key); `shown` is what is displayed.
pub fn with_output(full: &str, shown: &str) -> String {
    match table().get(&code_hash(full)) {
        Some(output) => format!("{shown}\n\n{}", comment(output)),
        None => shown.to_string(),
    }
}

fn dump_slot() -> &'static Mutex<BTreeMap<String, String>> {
    static DUMP: OnceLock<Mutex<BTreeMap<String, String>>> = OnceLock::new();
    DUMP.get_or_init(Default::default)
}

fn dumping() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CSDOC_DUMP_EXAMPLES").is_some())
}

/// Blocks wrapped in `Example(...)` need arguments that nobody can supply, so only top-level code runs.
fn runnable(code: &str) -> bool {
    !code
        .lines()
        .any(|line| line.starts_with("void Example") || line.starts_with("async Task Example"))
}

/// Remember a block for `write_dump` (only when `CSDOC_DUMP_EXAMPLES` is set).
pub fn record(code: &str) {
    if dumping() && runnable(code) {
        dump_slot()
            .lock()
            .unwrap()
            .insert(code_hash(code), code.to_string());
    }
}

/// Write every recorded block as JSON lines `{"h": hash, "code": ...}` for `tools/example-runner`.
pub fn write_dump() -> std::io::Result<Option<usize>> {
    let Some(path) = std::env::var_os("CSDOC_DUMP_EXAMPLES") else {
        return Ok(None);
    };
    let map = dump_slot().lock().unwrap();
    let mut output = String::new();

    for (hash, code) in map.iter() {
        output.push_str(&serde_json::json!({ "h": hash, "code": code }).to_string());
        output.push('\n');
    }

    std::fs::write(path, output)?;

    Ok(Some(map.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_stable() {
        assert_eq!(code_hash(""), "cbf29ce484222325");
        assert_eq!(code_hash("a"), "af63dc4c8601ec8c");
    }

    #[test]
    fn comment_matches_microsofts_layout() {
        assert_eq!(
            comment("3\n\nb c  \n"),
            "// The example displays the following output:\n//       3\n//\n//       b c"
        );
    }

    #[test]
    fn unrecorded_blocks_are_left_alone() {
        assert_eq!(with_output("int x = 1;", "int x = 1;"), "int x = 1;");
    }

    #[test]
    fn wrapped_blocks_are_not_runnable() {
        assert!(runnable("Console.WriteLine(1);"));
        assert!(!runnable("void Example(string s)\n{\n}"));
        assert!(!runnable("async Task Example()\n{\n}"));
    }
}
