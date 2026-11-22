//! Transparent command recorder for the independent M1 Agent trials.
//! Build with rustc; do not add this launcher to the product binary.
use std::{
    env, fs,
    io::{self, Write},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

fn quote(value: &str) -> String {
    let mut result = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            c if c < ' ' => result.push_str(&format!("\\u{:04x}", c as u32)),
            c => result.push(c),
        }
    }
    result.push('"');
    result
}

fn snapshot(source: &std::path::Path, target: &std::path::Path) -> io::Result<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_file() {
            fs::copy(entry.path(), target.join(entry.file_name()))?;
        } else if kind.is_dir() {
            snapshot(&entry.path(), &target.join(entry.file_name()))?;
        }
    }
    Ok(())
}

fn main() {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let audit = std::path::PathBuf::from(env::var_os("MDSPDF_BLIND_AUDIT").unwrap());
    let id = format!(
        "{}-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        std::process::id()
    );
    let missing = audit.join("missing-pandoc").exists();
    let mut command = Command::new(env::var_os("MDSPDF_BLIND_BINARY").unwrap());
    command.args(&arguments).stdin(Stdio::inherit());
    if missing {
        // Only the tested program loses Pandoc; Agent launch/auth/tools keep their PATH.
        command.env("PATH", audit.join("empty-path"));
    }
    let output = command.output().expect("launch tested mdspdf binary");
    snapshot(
        &env::current_dir().unwrap(),
        &audit.join(format!("{id}.files")),
    )
    .expect("snapshot trial artifacts");
    fs::write(audit.join(format!("{id}.stdout")), &output.stdout).unwrap();
    fs::write(audit.join(format!("{id}.stderr")), &output.stderr).unwrap();
    let args = arguments
        .iter()
        .map(|s| quote(&s.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(",");
    let code = output.status.code().unwrap_or(1);
    let record = format!(
        "{{\"id\":{},\"cwd\":{},\"argv\":[{}],\"exit_code\":{},\"pandoc_hidden\":{}}}",
        quote(&id),
        quote(&env::current_dir().unwrap().to_string_lossy()),
        args,
        code,
        missing
    );
    fs::write(audit.join(format!("{id}.json")), record).unwrap();
    io::stdout().write_all(&output.stdout).unwrap();
    io::stderr().write_all(&output.stderr).unwrap();
    std::process::exit(code);
}
