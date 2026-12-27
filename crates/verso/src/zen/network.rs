//! Choosing a Wi-Fi network. Amazon's `wifid` takes lists only through its
//! own IPC library, which KOReader's LuaJIT loads and this static program
//! can't, so `host/network.lua` asks it, as KOReader's own network list does.
use super::host;
use anyhow::{Context, Result, bail, ensure};
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Network {
    pub name: String,
    pub secured: bool,
    pub saved: bool,
    pub connected: bool,
    /// Signal strength in percent.
    pub signal: u8,
}

/// Runs one command; `lines` go to its input, so a password never shows in
/// the process list.
fn ask(command: &str, lines: &[&str]) -> Result<String> {
    let koreader = host::koreader().context("choosing a network needs KOReader in the koreader folder")?;
    let script = host::script().with_file_name("network.lua");
    let mut child = Command::new(koreader.join("luajit"))
        .arg(script)
        .arg(command)
        .current_dir(&koreader)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().expect("piped");
    for line in lines {
        ensure!(!line.contains('\n'), "a line break in the name or password");
        writeln!(input, "{line}")?;
    }
    drop(input);
    let output = child.wait_with_output()?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        bail!("{}", text.lines().last().unwrap_or("the Wi-Fi service didn't answer").trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The networks in range, the current one first, then by signal.
pub fn scan() -> Result<Vec<Network>> {
    Ok(parse(&ask("scan", &[])?))
}
fn parse(text: &str) -> Vec<Network> {
    let mut found: Vec<Network> = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(5, '\t');
        let mut next = || parts.next().unwrap_or_default();
        let (connected, saved, secured) = (next() == "1", next() == "1", next() == "1");
        let signal = next().parse::<u8>().unwrap_or(0).min(100);
        let name = next().to_owned();
        // Each access point of one network is listed on its own.
        match found.iter_mut().find(|n| n.name == name) {
            _ if name.is_empty() => {}
            Some(n) => n.signal = n.signal.max(signal),
            None => found.push(Network { name, secured, saved, connected, signal }),
        }
    }
    found.sort_by_key(|n| (!n.connected, std::cmp::Reverse(n.signal)));
    found
}
/// Joins a saved network.
pub fn connect(name: &str) -> Result<()> {
    ask("connect", &[name]).map(drop)
}
/// Saves a network and joins it; `password` is empty for an open one.
pub fn join(name: &str, password: &str) -> Result<()> {
    ensure!(password.is_empty() || (8..=64).contains(&password.len()), "a Wi-Fi password has 8 to 63 characters");
    ask("join", &[name, password]).map(drop)
}
pub fn forget(name: &str) -> Result<()> {
    ask("forget", &[name]).map(drop)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_list_and_merges_access_points() {
        let found = super::parse("0\t0\t1\t40\tCafe\n1\t1\t1\t60\tHome net\n0\t0\t1\t90\tCafe\n");
        assert_eq!(found.len(), 2);
        assert!(found[0].connected && found[0].name == "Home net" && found[1].signal == 90);
    }
}
