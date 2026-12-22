use anyhow::Result;
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub const VERSIONS_URL: &str = "https://downloads.openwrt.org/.versions.json";
pub const TOH_URL: &str = "https://openwrt.org/toh.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReleaseVersion(pub u32, pub u32);

impl fmt::Display for ReleaseVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.0, self.1)
    }
}

struct RepoConfig { name: &'static str, url: &'static str, default_branch: &'static str, auto_discover: bool }

const REPOS: &[RepoConfig] = &[
    RepoConfig { name: "openwrt", url: "https://github.com/openwrt/openwrt.git", default_branch: "main", auto_discover: true },
    RepoConfig { name: "firmware_qca-wireless", url: "https://github.com/openwrt/firmware_qca-wireless.git", default_branch: "main", auto_discover: false },
];

pub fn run_git(args: &[&str]) -> std::result::Result<String, String> {
    match Command::new("git").args(args).output() {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
        Err(e) => Err(e.to_string()),
    }
}

pub fn parse_ver_pair(s: &str) -> Option<ReleaseVersion> {
    let mut parts = s.trim().split('.');
    let maj = parts.next()?.parse().ok()?;
    let mino = parts.next()?.parse().ok()?;
    Some(ReleaseVersion(maj, mino))
}

fn format_size(b: u64) -> String {
    if b >= 102_400 { format!("{:.2} MB", b as f64 / 1_048_576.0) } else { format!("{} B", b) }
}

fn short_hash(h: Option<&str>) -> &str {
    h.map(|s| &s[..s.len().min(8)]).unwrap_or("unknown")
}

fn sync_remote_json(filename: &str, url: &str, check_only: bool, force: bool, min_bytes: u64) -> bool {
    let path = Path::new(filename);
    let (exists, size, age_h) = fs::metadata(path).ok().filter(|m| m.len() > min_bytes).map(|m| {
        let secs = |t: SystemTime| t.duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        (true, m.len(), (secs(SystemTime::now()) - m.modified().map(secs).unwrap_or(0.0)).max(0.0) / 3600.0)
    }).unwrap_or((false, 0, 9999.0));
    if exists && !force && age_h < 24.0 {
        println!("\n▶ [{}] up-to-date ({}, updated {:.1}h ago).", filename, format_size(size), age_h);
        return true;
    }
    if check_only {
        println!("\n▶ [{}] is {}.", filename, if exists { "stale (>24h)" } else { "missing" });
        return exists;
    }
    println!("\n▶ Downloading latest {} from {}...", filename, url);
    let tmp = format!("{}.tmp", filename);
    let bytes = ureq::get(url).set("User-Agent", "Mozilla/5.0").call().ok().and_then(|r| {
        let mut buf = Vec::new();
        r.into_reader().read_to_end(&mut buf).ok().map(|_| buf)
    });
    if let Some(b) = bytes.filter(|b| b.len() as u64 > min_bytes) {
        if fs::write(&tmp, &b).is_ok() && fs::rename(&tmp, path).is_ok() {
            println!("  ✔ Downloaded {} ({})", filename, format_size(b.len() as u64));
            return true;
        }
    }
    let _ = fs::remove_file(&tmp);
    println!("  ⚠️ Failed to refresh {}. {}", filename, if exists { "Using local cache." } else { "Proceeding without cache." });
    exists
}

pub fn parse_versions_json(path: &str) -> (Option<ReleaseVersion>, HashMap<String, String>) {
    let Ok(raw) = fs::read_to_string(path) else { return (None, HashMap::new()) };
    let Ok(data) = serde_json::from_str::<Value>(&raw) else { return (None, HashMap::new()) };
    let get_s = |k: &str| data.get(k).and_then(|x| x.as_str()).unwrap_or("").trim();
    let min_ver = parse_ver_pair(get_s("oldstable_version")).or_else(|| parse_ver_pair(get_s("stable_version")));
    let mut patches = HashMap::new();
    for key in ["stable_version", "oldstable_version", "upcoming_version"] {
        let val = get_s(key);
        let mut parts = val.split('.');
        if let (Some(maj), Some(mino), Some(pat)) = (parts.next(), parts.next(), parts.next()) {
            if maj.parse::<u32>().is_ok() && mino.parse::<u32>().is_ok() && pat.chars().take_while(|c| c.is_ascii_digit()).count() > 0 {
                patches.insert(format!("{}.{}", maj, mino), val.to_string());
            }
        }
    }
    (min_ver, patches)
}

fn parse_openwrt_branch(bare: &str) -> Option<ReleaseVersion> {
    let ver = bare.strip_prefix("openwrt-").and_then(parse_ver_pair)?;
    (bare == format!("openwrt-{}", ver)).then_some(ver)
}

pub fn list_local_release_refs(min_ver: Option<ReleaseVersion>) -> Vec<(ReleaseVersion, String)> {
    if !Path::new("openwrt/.git").exists() { return Vec::new(); }
    let Ok(out) = run_git(&["-C", "openwrt", "for-each-ref", "--format=%(refname:short)", "refs/heads/openwrt-*", "refs/remotes/origin/openwrt-*"]) else { return Vec::new() };
    let mut found: HashMap<ReleaseVersion, String> = HashMap::new();
    for r in out.lines().map(str::trim) {
        if let Some(ver) = parse_openwrt_branch(r.strip_prefix("origin/").unwrap_or(r)) {
            if min_ver.map(|m| ver >= m).unwrap_or(true) && (!found.contains_key(&ver) || !r.starts_with("origin/")) {
                found.insert(ver, r.to_string());
            }
        }
    }
    let mut items: Vec<_> = found.into_iter().collect();
    items.sort_by(|a, b| b.0.cmp(&a.0));
    items
}

fn list_release_branches_sorted(repo_url: Option<&str>) -> Vec<(ReleaseVersion, String)> {
    let mut found: HashMap<ReleaseVersion, String> = HashMap::new();
    if let Some(out) = repo_url.and_then(|u| run_git(&["ls-remote", "--heads", u, "openwrt-*"]).ok()) {
        for b in out.lines().filter_map(|l| l.split_whitespace().nth(1)?.strip_prefix("refs/heads/")) {
            if let Some(ver) = parse_openwrt_branch(b) { found.insert(ver, b.to_string()); }
        }
    }
    if !found.is_empty() {
        let mut items: Vec<_> = found.into_iter().collect();
        items.sort_by(|a, b| b.0.cmp(&a.0));
        return items;
    }
    list_local_release_refs(None).into_iter().map(|(v, r)| (v, r.strip_prefix("origin/").unwrap_or(&r).to_string())).collect()
}

pub fn resolve_min_openwrt_release(repo_url: Option<&str>, versions_path: &str) -> Option<ReleaseVersion> {
    parse_versions_json(versions_path).0.or_else(|| {
        let branches = list_release_branches_sorted(repo_url);
        branches.get(1.min(branches.len().saturating_sub(1))).map(|(v, _)| *v)
    })
}

pub fn discover_active_release_branches(repo_url: &str, min_ver: Option<ReleaseVersion>) -> Vec<String> {
    let branches = list_release_branches_sorted(Some(repo_url));
    match min_ver {
        None => branches.into_iter().take(2).map(|(_, b)| b).collect(),
        Some(m) => branches.into_iter().filter(|(v, _)| *v >= m).map(|(_, b)| b).collect(),
    }
}

fn get_remote_commit(url: &str, branch: &str) -> Option<String> {
    let suffix = format!("/{}", branch);
    run_git(&["ls-remote", "--heads", url, branch]).ok()?.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let sha = it.next()?;
        it.next()?.ends_with(&suffix).then(|| sha.to_string())
    })
}

fn get_local_commit(dir: &str, reference: &str) -> Option<String> {
    run_git(&["-C", dir, "rev-parse", reference]).ok().filter(|s| !s.is_empty())
}

fn fetch_branch(dir: &str, branch: &str) {
    let refspec = format!("+{}:{}", branch, branch);
    let _ = run_git(&["-C", dir, "fetch", "origin", &refspec, "--depth", "1"]);
}

fn sync_repository(cfg: &RepoConfig, check_only: bool, force: bool) -> bool {
    let extra: Vec<String> = if cfg.auto_discover {
        let discovered = discover_active_release_branches(cfg.url, resolve_min_openwrt_release(Some(cfg.url), "versions.json"));
        if !discovered.is_empty() { println!("  🔍 Auto-discovered active releases: {}", discovered.join(", ")); }
        discovered
    } else { Vec::new() };

    println!("\n▶ Checking [{}] ({})...", cfg.name, cfg.url);
    if !Path::new(cfg.name).join(".git").exists() {
        if check_only { println!("  ❌ [{}] is NOT cloned.", cfg.name); return false; }
        if let Err(err) = run_git(&["clone", "--depth", "1", "-b", cfg.default_branch, cfg.url, cfg.name]) {
            println!("  ❌ Failed to clone {}: {}", cfg.name, err);
            return false;
        }
        for b in &extra { fetch_branch(cfg.name, b); }
        println!("  ✔ [{}] cloned at {}.", cfg.name, short_hash(get_local_commit(cfg.name, "HEAD").as_deref()));
        return true;
    }

    let local = get_local_commit(cfg.name, "HEAD");
    let Some(remote) = get_remote_commit(cfg.url, cfg.default_branch) else {
        println!("  ⚠️ Could not reach remote for {}. Using local copy at {}.", cfg.name, short_hash(local.as_deref()));
        return true;
    };
    if local.as_deref() != Some(remote.as_str()) || force {
        if check_only {
            println!("  ⚡ [{}] has updates ({} -> {}).", cfg.name, short_hash(local.as_deref()), short_hash(Some(&remote)));
            return true;
        }
        if run_git(&["-C", cfg.name, "pull", "--ff-only"]).is_err() {
            let _ = run_git(&["-C", cfg.name, "fetch", "--depth", "1", "origin", cfg.default_branch]);
            let _ = run_git(&["-C", cfg.name, "reset", "--hard", &format!("origin/{}", cfg.default_branch)]);
        }
        println!("  ✔ [{}] updated to {}.", cfg.name, short_hash(Some(&remote)));
    } else {
        println!("  ✔ [{}] is UP-TO-DATE ({}).", cfg.name, short_hash(local.as_deref()));
    }

    for b in &extra {
        let (b_remote, b_local) = (get_remote_commit(cfg.url, b), get_local_commit(cfg.name, b));
        if let Some(ref br) = b_remote.filter(|br| b_local.as_deref() != Some(br.as_str())) {
            if !check_only { fetch_branch(cfg.name, b); }
            println!("  {} Release ref [{}] -> {}.", if check_only { "⚡" } else { "🔄" }, b, short_hash(Some(br)));
        } else {
            println!("  ✔ Release ref [{}] is up-to-date ({}).", b, short_hash(b_local.as_deref()));
        }
    }
    true
}

pub fn sync_all(check_only: bool, force: bool) -> Result<bool> {
    sync_remote_json("versions.json", VERSIONS_URL, check_only, force, 50);
    sync_remote_json("toh.json", TOH_URL, check_only, force, 10_000);
    let ok = REPOS.iter().fold(true, |acc, cfg| sync_repository(cfg, check_only, force) && acc);
    println!("{}", if ok { "\n✨ All repositories ready!" } else { "\n⚠️ Some repositories had issues." });
    Ok(ok)
}
