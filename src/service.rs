use anyhow::{Context, Result, ensure};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};
use tempfile::NamedTempFile;

const LABEL: &str = "local.space-scout";
const LAUNCHCTL: &str = "/bin/launchctl";

fn domain() -> String {
    // SAFETY: getuid takes no arguments and has no preconditions.
    format!("gui/{}", unsafe { libc::getuid() })
}

fn agent_path(home: &Path) -> PathBuf {
    home.join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist"))
}

fn plist(executable: &Path, minutes: u32, mode: &str) -> Result<String> {
    let path = executable
        .to_str()
        .context("Executable path must be UTF-8")?
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let seconds = u64::from(minutes) * 60;
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array><string>{path}</string><string>run</string><string>{mode}</string></array>
  <key>RunAtLoad</key><true/>
  <key>StartInterval</key><integer>{seconds}</integer>
  <key>ProcessType</key><string>Background</string>
</dict>
</plist>
"#
    ))
}

fn checked(command: &mut Command) -> Result<()> {
    let output = command.output().context("Could not run launchctl")?;
    ensure!(
        output.status.success(),
        "{command:?} failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

fn unload() -> Result<()> {
    let target = format!("{}/{LABEL}", domain());
    let state = Command::new(LAUNCHCTL).args(["print", &target]).output()?;
    if state.status.code() == Some(113) {
        // launchctl print reports 113 when the service is already absent.
        return Ok(());
    }
    ensure!(
        state.status.success(),
        "Could not inspect {target}: {}",
        String::from_utf8_lossy(&state.stderr).trim()
    );
    checked(Command::new(LAUNCHCTL).args(["bootout", "--wait", &target]))
}

pub fn schedule(home: &Path, minutes: u32, mode: &str) -> Result<()> {
    let contents = plist(&env::current_exe()?, minutes, mode)?;
    let path = agent_path(home);
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut file = NamedTempFile::new_in(dir)?;
    file.write_all(contents.as_bytes())?;
    file.persist(&path)
        .context("Could not install the launch agent")?;
    unload()?;
    checked(
        Command::new(LAUNCHCTL)
            .arg("bootstrap")
            .arg(domain())
            .arg(path),
    )
}

pub fn stop(home: &Path) -> Result<()> {
    unload()?;
    match fs::remove_file(agent_path(home)) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => Ok(result?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_a_single_escaped_path_and_interval_in_seconds() {
        let xml = plist(Path::new("/Users/A & B/<tools>/space-scout"), 7, "report").unwrap();
        assert!(xml.contains("<key>Label</key><string>local.space-scout</string>"));
        assert!(xml.contains("<array><string>/Users/A &amp; B/&lt;tools&gt;/space-scout</string><string>run</string><string>report</string></array>"));
        assert!(!xml.contains("--ollama"));
        assert!(xml.contains("<key>StartInterval</key><integer>420</integer>"));
        assert!(xml.contains("<key>RunAtLoad</key><true/>"));
        assert!(xml.contains("<key>ProcessType</key><string>Background</string>"));
    }

    #[test]
    fn passes_mode_without_legacy_flag() {
        for mode in ["report", "ask", "yolo"] {
            let xml = plist(Path::new("/space-scout"), 20, mode).unwrap();
            assert!(xml.contains(&format!(
                "<string>run</string><string>{mode}</string></array>"
            )));
            assert!(!xml.contains("--ollama"));
        }
    }
}
