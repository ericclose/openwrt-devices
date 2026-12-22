use crate::sync::{
    list_local_release_refs, parse_ver_pair, parse_versions_json, resolve_min_openwrt_release,
    run_git, ReleaseVersion,
};
use anyhow::{Context, Result};
use chrono::Local;
use rayon::prelude::*;
use regex::{Regex, RegexSet};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use walkdir::WalkDir;

macro_rules! re {
    ($pat:expr) => {{
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| Regex::new($pat).unwrap())
    }};
}

struct WifiRuleMeta { bands: &'static [&'static str], standards: &'static [&'static str], chips: &'static [&'static str] }

fn wifi_matcher() -> &'static (RegexSet, Vec<WifiRuleMeta>) {
    static MATCHER: OnceLock<(RegexSet, Vec<WifiRuleMeta>)> = OnceLock::new();
    MATCHER.get_or_init(|| {
        let defs: &[(&str, &[&str], &[&str], &[&str])] = &[
            (r"(?i)\b(?:802\.11bn|wi-?fi[ _-]?8\b)", &["2.4GHz", "5GHz", "6GHz", "7GHz"], &["Wi-Fi 8 (802.11bn UHR)"], &["Wi-Fi 8 (802.11bn)"]),
            (r"(?i)kmod-ath12k|ath12k|qcn9274|qcn6274|qcn6224|ipq95|ipq53|ipq54|kmod-mt7996|mt7996|mt7992|mt7990|802\.11be|wi-?fi[ _-]?7", &["2.4GHz", "5GHz", "6GHz"], &["Wi-Fi 7 (802.11be)"], &[]),
            (r"(?i)kmod-mt7916|kmod-mt7915|kmod-mt7981|kmod-mt7986|mt7986|mt7981", &["2.4GHz", "5GHz"], &["Wi-Fi 6 (802.11ax)"], &["MediaTek Filogic (MT7981/MT7986/MT7915)"]),
            (r"(?i)kmod-ath11k|ipq807|ipq60|ipq50|qcn9074|qcn6122", &["2.4GHz", "5GHz"], &["Wi-Fi 6 (802.11ax)"], &["Qualcomm IPQ807x / IPQ60xx / IPQ50xx"]),
            (r"(?i)kmod-rtw89", &["2.4GHz", "5GHz", "6GHz"], &["Wi-Fi 6/6E (802.11ax)"], &["Realtek 8852"]),
            (r"(?i)kmod-ath10k|qca988|qca998", &["2.4GHz", "5GHz"], &["Wi-Fi 5 (802.11ac)"], &["Qualcomm Atheros QCA988x / QCA998x"]),
            (r"(?i)kmod-mt7615|kmod-mt76x2|kmod-mt7610|kmod-mt76x0", &["2.4GHz", "5GHz"], &["Wi-Fi 5 (802.11ac)"], &["MediaTek MT7615 / MT7612E"]),
            (r"(?i)kmod-brcmfmac|bcm4345|bcm4343", &["2.4GHz", "5GHz"], &["Wi-Fi 5 (802.11ac)"], &["Broadcom BCM43xxx"]),
            (r"(?i)kmod-rtw88", &["2.4GHz", "5GHz"], &["Wi-Fi 5 (802.11ac)"], &["Realtek 8821 / 8822"]),
            (r"(?i)kmod-ath9k|ar93|ar95|qca95", &["2.4GHz", "5GHz"], &["Wi-Fi 4 (802.11n)"], &["Qualcomm Atheros AR9xxx / QCA95xx"]),
            (r"(?i)kmod-mt7603|kmod-mt7628|kmod-mt7620", &["2.4GHz"], &["Wi-Fi 4 (802.11n)"], &["MediaTek MT7603E / MT7628 / MT7620"]),
            (r"(?i)kmod-rt2800", &["2.4GHz"], &["Wi-Fi 4 (802.11n)"], &["Ralink RT28xx / RT30xx"]),
            (r"(?i)kmod-b43|kmod-brcmsmac", &["2.4GHz", "5GHz"], &["Wi-Fi 4 (802.11n)"], &["Broadcom BCM43xx Legacy"]),
        ];
        let set = RegexSet::new(defs.iter().map(|d| d.0)).unwrap();
        let meta = defs.iter().map(|d| WifiRuleMeta { bands: d.1, standards: d.2, chips: d.3 }).collect();
        (set, meta)
    })
}

const VENDOR_PREFIXES: &[(&str, &str)] = &[
    ("tplink", "TP-Link"), ("tp-link", "TP-Link"), ("d-link", "D-Link"), ("dlink", "D-Link"),
    ("glinet", "GL.iNet"), ("gl-inet", "GL.iNet"), ("gl_inet", "GL.iNet"), ("netgear", "NETGEAR"),
    ("xiaomi", "Xiaomi"), ("redmi", "Xiaomi"), ("asus", "ASUS"), ("zyxel", "Zyxel"),
    ("linksys", "Linksys"), ("ubiquiti", "Ubiquiti"), ("ubnt", "Ubiquiti"), ("avm", "AVM"),
    ("huawei", "Huawei"), ("zte", "ZTE"), ("cisco", "Cisco"), ("raspberrypi", "Raspberry Pi"),
    ("rpi", "Raspberry Pi"), ("friendlyelec", "FriendlyElec"), ("friendlyarm", "FriendlyElec"),
    ("bananapi", "Banana Pi"), ("mercusys", "Mercusys"), ("tenda", "Tenda"), ("totolink", "TOTOLINK"),
    ("buffalo", "Buffalo"), ("cudy", "Cudy"), ("engenius", "EnGenius"), ("mikrotik", "MikroTik"),
    ("elecom", "ELECOM"), ("arcadyan", "Arcadyan"), ("comfast", "COMFAST"), ("openmesh", "OpenMesh"),
    ("radxa", "Radxa"), ("iptime", "ipTIME"), ("nxp", "NXP"), ("alfa", "ALFA Network"),
    ("allnet", "ALLNET"), ("actiontec", "Actiontec"), ("adtran", "Adtran"), ("aerohive", "Aerohive"),
    ("belkin", "Belkin"), ("edimax", "Edimax"), ("h3c", "H3C"), ("honor", "Honor"),
    ("lenovo", "Lenovo"), ("netcore", "Netcore"), ("qihoo", "Qihoo 360"), ("phicomm", "Phicomm"),
    ("wavlink", "Wavlink"), ("yuncore", "YunCore"), ("zbtlink", "Zbtlink"), ("zbt", "Zbtlink"),
    ("hpe", "HPE"), ("nec", "NEC"), ("teltonika", "Teltonika"), ("sophos", "Sophos"),
];

fn is_empty_value(s: &str) -> bool {
    matches!(s, "" | "-" | "none" | "None" | "NULL" | "null" | "Please select")
}

fn split_vendor_model(dev_id: &str) -> (String, String) {
    let clean = dev_id.to_lowercase().replace('-', "_");
    for (pref, vname) in VENDOR_PREFIXES {
        let p = pref.replace('-', "_");
        if clean.starts_with(&p) && clean.as_bytes().get(p.len()) == Some(&b'_') {
            let rem = dev_id.get(pref.len()..).unwrap_or("").trim_start_matches(['-', '_']);
            return ((*vname).into(), rem.replace('_', " ").trim().into());
        }
    }
    if let Some((p1, p2)) = dev_id.split_once('_') {
        let mut c = p1.chars();
        let cap = c.next().map(|x| x.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
        return (cap, p2.replace('_', " ").trim().into());
    }
    ("Generic".into(), dev_id.replace('_', " ").trim().into())
}

fn clean_vendor(v: Option<&str>) -> String {
    let v = v.unwrap_or("").trim();
    if v.is_empty() {
        return String::new();
    }
    let low = v.to_lowercase();
    VENDOR_PREFIXES.iter().find(|(p, _)| *p == low).map(|(_, n)| (*n).into()).unwrap_or_else(|| v.into())
}

#[derive(Clone, Copy, Debug)]
struct PortInfo { role: &'static str, speed: u32, sfp: bool }

#[derive(Clone, Debug)]
struct SourceProfile {
    profile_id: String, brand: String, model: String, version: String, target: String, subtarget: String,
    packagearchitecture: String, cpu: String, ethernet_summary: String, usbports: String, sataports: String,
    bootloader: String, buttoncount: String, firmware_files: Vec<String>, dts: String, supported_devices: String,
    wifi_bands: Vec<String>, wifi_standards: Vec<String>, wifi_chips: Vec<String>, releases: Vec<String>,
}

impl SourceProfile {
    fn extra_str_fields(&self) -> [(&'static str, &str); 8] {
        [
            ("target", &self.target), ("subtarget", &self.subtarget), ("packagearchitecture", &self.packagearchitecture),
            ("cpu", &self.cpu), ("bootloader", &self.bootloader), ("usbports", &self.usbports),
            ("sataports", &self.sataports), ("buttoncount", &self.buttoncount),
        ]
    }
}

pub fn sort_releases<I: IntoIterator<Item = S>, S: AsRef<str>>(rels: I) -> Vec<String> {
    let mut out: Vec<String> = rels.into_iter().map(|r| r.as_ref().to_string()).collect::<HashSet<_>>().into_iter().collect();
    out.sort_by(|a, b| {
        let key = |s: &str| if s == "SNAPSHOT" { (0, 0, 0) } else if let Some(v) = parse_ver_pair(s) { (1, v.0, v.1) } else { (0, 0, 1) };
        key(b).cmp(&key(a)).then_with(|| a.cmp(b))
    });
    out
}

pub fn parse_toh_releases(rel_str: &str, min_ver: ReleaseVersion) -> (Vec<String>, HashMap<String, String>) {
    let mut rels = Vec::new();
    let mut patches: HashMap<String, (u32, String)> = HashMap::new();
    let low = rel_str.to_lowercase();
    for caps in re!(r"\b(\d+)\.(\d+)(?:\.(\d+))?\b").captures_iter(&low) {
        let (Ok(maj), Ok(mino)) = (caps[1].parse::<u32>(), caps[2].parse::<u32>()) else { continue };
        if ReleaseVersion(maj, mino) >= min_ver {
            let series = format!("{}.{}", maj, mino);
            if !rels.contains(&series) {
                rels.push(series.clone());
            }
            if let Some(Ok(p)) = caps.get(3).map(|m| m.as_str().parse::<u32>()) {
                if patches.get(&series).map(|(prev, _)| p > *prev).unwrap_or(true) {
                    patches.insert(series.clone(), (p, format!("{}.{}", series, p)));
                }
            }
        }
    }
    if low.contains("snapshot") || low.contains("master") {
        rels.push("SNAPSHOT".into());
    }
    (sort_releases(rels), patches.into_iter().map(|(k, (_, v))| (k, v)).collect())
}

pub fn sanitize_id_slug(base_id: &str) -> String {
    let cand = re!(r"[^a-zA-Z0-9_\-\.]+")
        .replace_all(base_id, "_")
        .trim_matches(|c| matches!(c, '_' | '-' | '.'))
        .to_lowercase();
    if cand.is_empty() { "device".into() } else { cand }
}

pub fn extract_profile_from_url(fname: &str, tgt: &str, sub: &str) -> Option<String> {
    if tgt.is_empty() || fname.is_empty() { return None; }
    let low = fname.to_lowercase();
    let prefix = if sub.is_empty() { format!("-{}-", tgt) } else { format!("-{}-{}-", tgt, sub) };
    let mut rest = &low[low.find(&prefix)? + prefix.len()..];
    if sub.is_empty() {
        let dash = rest.find('-')?;
        if dash == 0 || !rest[..dash].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { return None; }
        rest = &rest[dash + 1..];
    }
    let m = re!(r"-(?:squashfs|initramfs|ext4|ubifs|factory|sysupgrade|kernel|rootfs|sdcard|combined|tftp|u-boot|ramdisk)").find(rest)?;
    let slug = &rest[..m.start()];
    (!slug.is_empty()).then(|| slug.to_string())
}

fn read_lossy(path: &Path) -> Option<String> { fs::read(path).ok().map(|b| String::from_utf8_lossy(&b).into_owned()) }
fn join_mk_lines(content: &str) -> String { if content.contains('\\') { re!(r"\\\r?\n[ \t]*").replace_all(content, " ").into_owned() } else { content.to_string() } }

fn speed_from_phy_mode(phy: &str, check_mii_100m: bool) -> u32 {
    let pm = phy.to_lowercase();
    if pm.contains("10g") || pm.contains("usxgmii") || pm.contains("10000") { 10000 }
    else if pm.contains("5g") { 5000 }
    else if pm.contains("2500") || pm.contains("2.5g") { 2500 }
    else if check_mii_100m && pm.contains("mii") && !pm.contains("rgmii") && !pm.contains("sgmii") && !pm.contains("gmii") { 100 }
    else { 1000 }
}

fn speed_from_iface_token(tok: &str) -> u32 {
    if tok.contains("10g") { 10000 } else if tok.contains("2.5g") || tok.contains("2p5g") { 2500 } else { 1000 }
}

struct LinuxTreeFiles { dts_files: Vec<PathBuf>, net_files: Vec<PathBuf>, target_mks: Vec<(String, String, PathBuf)>, image_mks: Vec<PathBuf> }

fn scan_linux_tree() -> LinuxTreeFiles {
    let mut out = LinuxTreeFiles { dts_files: vec![], net_files: vec![], target_mks: vec![], image_mks: vec![] };
    let root = Path::new("openwrt/target/linux");
    if !root.exists() { return out; }
    let iter = WalkDir::new(root).into_iter().filter_entry(|e| {
        if !e.file_type().is_dir() { return true; }
        let n = e.file_name().to_str().unwrap_or("");
        !(n.starts_with("patches-") || n.starts_with("backport-") || n.starts_with("pending-") || n.starts_with("hack-") || n == "modules")
    });
    for e in iter.filter_map(|e| e.ok()).filter(|e| e.file_type().is_file()) {
        let (p, depth) = (e.path(), e.depth());
        let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if fname.ends_with(".dts") || fname.ends_with(".dtsi") {
            let s = p.to_string_lossy();
            if fname.ends_with(".dts") || s.contains("/dts/") || s.contains("/files") { out.dts_files.push(p.to_path_buf()); }
        } else if fname == "02_network" && p.to_string_lossy().ends_with("/base-files/etc/board.d/02_network") {
            out.net_files.push(p.to_path_buf());
        } else if depth == 2 && fname == "Makefile" {
            if let Some(t) = p.strip_prefix(root).ok().and_then(|r| r.components().next()) {
                out.target_mks.push((t.as_os_str().to_string_lossy().into_owned(), String::new(), p.to_path_buf()));
            }
        } else if depth == 3 && fname == "target.mk" {
            if let Ok(r) = p.strip_prefix(root) {
                let mut cs = r.components();
                if let (Some(t), Some(st)) = (cs.next(), cs.next()) {
                    out.target_mks.push((t.as_os_str().to_string_lossy().into_owned(), st.as_os_str().to_string_lossy().into_owned(), p.to_path_buf()));
                }
            }
        } else if depth <= 5 && p.parent().and_then(|x| x.file_name()).and_then(|x| x.to_str()) == Some("image")
            && (fname == "Makefile" || fname.ends_with(".mk"))
        {
            out.image_mks.push(p.to_path_buf());
        }
    }
    out.dts_files.sort_by(|a, b| (a.extension().and_then(|e| e.to_str()) == Some("dts")).cmp(&(b.extension().and_then(|e| e.to_str()) == Some("dts"))).then_with(|| a.cmp(b)));
    out.net_files.sort();
    out.image_mks.sort();
    out
}

fn port_from_body(body: &str, name: &str, check_mii: bool) -> PortInfo {
    let sm = re!(r"(?:max-)?speed\s*=\s*<([0-9]+)>").captures(body);
    let pm = re!(r#"phy-mode\s*=\s*"([^"]+)""#).captures(body);
    let sfp_m = re!(r"sfp\s*=").is_match(body);
    let speed = sm.as_ref().and_then(|c| c[1].parse().ok())
        .or_else(|| pm.as_ref().map(|c| speed_from_phy_mode(&c[1], check_mii)))
        .unwrap_or(1000);
    let sfp = sfp_m || name.contains("sfp") || (check_mii && pm.as_ref().map(|c| c[1].to_lowercase().contains("10gbase-r")).unwrap_or(false));
    let role = if name.contains("wan") { "wan" } else if sfp { "sfp" } else { "lan" };
    PortInfo { role, speed, sfp }
}

fn parse_dts_ports_and_buttons(paths: &[PathBuf]) -> (HashMap<String, Vec<PortInfo>>, HashMap<String, String>) {
    static BTN_SET: OnceLock<RegexSet> = OnceLock::new();
    let btn_set = BTN_SET.get_or_init(|| {
        RegexSet::new([r"(?i)reset|KEY_RESTART", r"(?i)wps|KEY_WPS_BUTTON", r"(?i)rfkill|wifi|KEY_RFKILL", r"(?i)mesh|KEY_MESH"]).unwrap()
    });
    const BTN_NAMES: [&str; 4] = ["Reset", "WPS", "Wi-Fi", "Mesh"];

    let results: Vec<_> = paths.par_iter().filter_map(|path| {
        let content = read_lossy(path)?;
        let fname = path.file_name()?.to_string_lossy();
        let is_dts = fname.ends_with(".dts");
        let s_path = path.to_string_lossy();
        let bname = fname.trim_end_matches(".dtsi").trim_end_matches(".dts").to_lowercase();
        let mut ports = Vec::new();
        if (s_path.contains("/dts/") || s_path.contains("/files")) && (content.contains("port@") || content.contains("openwrt,netdev-name")) {
            for caps in re!(r"(?s)port@([0-9a-fA-F]+)\s*\{([^}]+)\}").captures_iter(&content) {
                let body = &caps[2];
                let label = re!(r#"label\s*=\s*"([^"]+)""#).captures(body).map(|c| c[1].to_lowercase()).unwrap_or_default();
                if label == "cpu" || label == "dsa" { continue; }
                if !label.is_empty() || re!(r#"(?:max-)?speed\s*=|phy-mode\s*=|sfp\s*="#).is_match(body) {
                    ports.push(port_from_body(body, &label, true));
                }
            }
            for caps in re!(r#"openwrt,netdev-name\s*=\s*"([^"]+)";"#).captures_iter(&content) {
                let nd_l = caps[1].to_lowercase();
                if nd_l.contains("cpu") { continue; }
                let tail = &content[caps.get(0).unwrap().end()..];
                let end = re!(r"\n\s*\w+[\s\{]").find(tail).map(|m| m.start()).unwrap_or(tail.len());
                ports.push(port_from_body(&tail[..end], &nd_l, false));
            }
        }
        let buttons = is_dts.then(|| {
            let m = btn_set.matches(&content);
            let btns: Vec<&str> = (0..4).filter(|&i| m.matched(i)).map(|i| BTN_NAMES[i]).collect();
            (!btns.is_empty()).then(|| btns.join(", "))
        }).flatten();
        if ports.is_empty() && buttons.is_none() { None } else { Some((bname, (!ports.is_empty()).then_some(ports), buttons)) }
    }).collect();

    let (mut dts_ports, mut dts_buttons) = (HashMap::new(), HashMap::new());
    for (k, p, b) in results {
        if let Some(pts) = p { dts_ports.insert(k.clone(), pts); }
        if let Some(btn) = b { dts_buttons.insert(k, btn); }
    }
    (dts_ports, dts_buttons)
}

fn parse_board_network(net_files: &[PathBuf]) -> HashMap<String, Vec<PortInfo>> {
    let mut map = HashMap::new();
    for f in net_files {
        let Some(content) = read_lossy(f) else { continue };
        for caps in re!(r"(?s)([a-zA-Z0-9_\-,\*\|]+)\)\s*(.*?);;").captures_iter(&content) {
            let code = &caps[2];
            let mut ports = Vec::new();
            if let Some(lw) = re!(r#"ucidef_set_interfaces_lan_wan\s+"([^"]+)"\s+"([^"]+)""#).captures(code) {
                for tok in lw[2].split_whitespace() {
                    let t = tok.to_lowercase();
                    ports.push(PortInfo { role: "wan", speed: speed_from_iface_token(&t), sfp: t.contains("sfp") });
                }
                for tok in lw[1].split_whitespace() {
                    let t = tok.to_lowercase();
                    let sfp = t.contains("sfp");
                    ports.push(PortInfo { role: if sfp && !t.contains("lan") { "sfp" } else { "lan" }, speed: speed_from_iface_token(&t), sfp });
                }
            } else {
                for sw in re!(r#""(\d+):([^"]+)""#).captures_iter(code) {
                    let r = sw[2].to_lowercase();
                    if r.contains("lan") { ports.push(PortInfo { role: "lan", speed: 1000, sfp: false }); }
                    else if r.contains("wan") { ports.push(PortInfo { role: "wan", speed: 1000, sfp: false }); }
                }
            }
            if !ports.is_empty() {
                for b in caps[1].split('|') {
                    let b = b.trim().trim_matches(|c| c == '"' || c == '\'' || c == ' ');
                    if !b.is_empty() && !b.contains('*') {
                        map.insert(b.to_lowercase(), ports.clone());
                    }
                }
            }
        }
    }
    map
}

fn parse_target_metadata(target_mks: &[(String, String, PathBuf)]) -> (HashMap<String, String>, HashMap<(String, String), Vec<String>>) {
    let (mut archs, mut defaults) = (HashMap::new(), HashMap::new());
    for (tgt, sub, path) in target_mks {
        let Some(raw) = read_lossy(path) else { continue };
        if sub.is_empty() {
            let arch = re!(r"ARCH\s*[:\+\?]?=\s*([a-zA-Z0-9_\-]+)").captures(&raw).map(|c| c[1].trim().to_string()).unwrap_or_default();
            let cpu = re!(r"CPU_TYPE\s*[:\+\?]?=\s*([a-zA-Z0-9_\-]+)").captures(&raw).map(|c| c[1].trim().to_string()).unwrap_or_default();
            archs.insert(tgt.clone(), if cpu.is_empty() { arch } else { format!("{}_{}", arch, cpu) });
        }
        let content = join_mk_lines(&raw);
        let pkgs: Vec<String> = re!(r"DEFAULT_PACKAGES\s*[:\+\?]?=\s*([^\n]+)")
            .captures_iter(&content)
            .flat_map(|c| c[1].split_whitespace().map(str::to_string).collect::<Vec<_>>())
            .filter(|t| !t.starts_with('$') && !t.starts_with('#'))
            .collect();
        if !pkgs.is_empty() {
            defaults.insert((tgt.clone(), sub.clone()), pkgs);
        }
    }
    (archs, defaults)
}

fn format_dts_ethernet_summary(ports: &[PortInfo], target: &str, subtarget: &str, soc: &str) -> String {
    if ports.is_empty() { return String::new(); }
    let low = format!("{}/{} {}", target, subtarget, soc).to_lowercase();
    let is_fe = low.contains("mt7628") || low.contains("mt7620") || low.contains("rt305x");
    let mut counts: HashMap<(u32, bool, &'static str), usize> = HashMap::new();
    for p in ports {
        let spd = if is_fe && p.speed == 1000 && !p.sfp { 100 } else { p.speed };
        *counts.entry((spd, p.sfp, p.role)).or_insert(0) += 1;
    }
    let role_ord = |r: &str| match r { "wan" => 0, "lan" => 1, "sfp" => 2, _ => 3 };
    let mut keys: Vec<_> = counts.keys().copied().collect();
    keys.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| role_ord(a.2).cmp(&role_ord(b.2))).then_with(|| a.1.cmp(&b.1)));
    keys.into_iter().map(|k @ (spd, sfp, role)| {
        let lbl = if sfp {
            if spd >= 10000 { "10G SFP+".into() } else if spd >= 2500 { "2.5G SFP".into() } else { "1G SFP".into() }
        } else {
            let base = if spd >= 10000 { "10GbE" } else if spd >= 5000 { "5GbE" } else if spd >= 2500 { "2.5GbE" } else if spd >= 1000 { "1GbE" } else { "100M" };
            if role == "wan" || role == "lan" { format!("{} {}", base, role.to_uppercase()) } else { base.into() }
        };
        format!("{}x {}", counts[&k], lbl)
    }).collect::<Vec<_>>().join(" + ")
}

pub fn format_toh_ethernet_summary(entry: &Map<String, Value>) -> String {
    let parse_cnt = |k: &str| -> u32 {
        entry.get(k).and_then(|v| v.as_str()).and_then(|s| re!(r"\d+").find(s)).and_then(|m| m.as_str().parse().ok()).unwrap_or(0)
    };
    let sfpp = parse_cnt("sfp_plus_ports");
    let p10g = parse_cnt("ethernet10gports");
    let mut parts = Vec::new();
    if sfpp > 0 { parts.push(format!("{}x 10G SFP+", sfpp)); }
    if p10g > 0 && p10g != sfpp { parts.push(format!("{}x 10GbE", p10g)); }
    for (k, lbl) in [
        ("ethernet5gports", "5GbE"), ("ethernet2_5gports", "2.5GbE"),
        ("sfp_ports", "1G SFP"), ("ethernet1gports", "1GbE"), ("ethernet100mports", "100M"),
    ] {
        let n = parse_cnt(k);
        if n > 0 { parts.push(format!("{}x {}", n, lbl)); }
    }
    parts.join(" + ")
}

fn resolve_device_block(dev_id: &str, raw_blocks: &HashMap<String, String>, depth: u8) -> String {
    let Some(body) = raw_blocks.get(dev_id) else { return String::new() };
    if depth >= 4 || body.is_empty() { return body.clone(); }
    let parents: Vec<String> = re!(r"\$\((?:call\s+)?Device/([a-zA-Z0-9_\-\.]+)\)")
        .captures_iter(body)
        .filter_map(|c| {
            let p = &c[1];
            (p != dev_id && raw_blocks.contains_key(p)).then(|| resolve_device_block(p, raw_blocks, depth + 1))
        })
        .collect();
    if parents.is_empty() { body.clone() } else { format!("{}\n{}", parents.join("\n"), body) }
}

fn extract_effective_packages(body: &str, default_pkgs: &[String]) -> Vec<String> {
    let mut eff = default_pkgs.to_vec();
    for caps in re!(r"DEVICE_PACKAGES\s*(:=|\+=|\?=|=)\s*([^\n]+)").captures_iter(body) {
        if &caps[1] == ":=" { eff = default_pkgs.to_vec(); }
        for tok in caps[2].split_whitespace().filter(|t| !t.starts_with('$') && !t.starts_with('#')) {
            if let Some(rem) = tok.strip_prefix('-') {
                if let Some(pos) = eff.iter().position(|x| x == rem) { eff.remove(pos); }
            } else if !eff.iter().any(|x| x == tok) {
                eff.push(tok.to_string());
            }
        }
    }
    eff
}

struct SourceContext {
    branch_devs: BTreeMap<String, HashSet<String>>, dts_ports: HashMap<String, Vec<PortInfo>>,
    board_net: HashMap<String, Vec<PortInfo>>, target_archs: HashMap<String, String>,
    dts_buttons: HashMap<String, String>, qca_bdfs: HashMap<String, Vec<String>>,
    target_defaults: HashMap<(String, String), Vec<String>>,
}

impl SourceContext {
    fn default_packages(&self, target: &str, subtarget: &str) -> Vec<String> {
        let mut pkgs = self.target_defaults.get(&(target.into(), String::new())).cloned().unwrap_or_default();
        if let Some(sub) = self.target_defaults.get(&(target.into(), subtarget.into())) {
            pkgs.extend(sub.iter().cloned());
        }
        pkgs
    }
}

fn clean_mk_expr(val: &str, soc: &str) -> String {
    let mut s = val.trim().to_string();
    if !soc.is_empty() && !s.is_empty() {
        s = s.replace("$$(SOC)", soc).replace("$(SOC)", soc);
    }
    if s.contains("$(") || s.contains("${") { String::new() } else { s }
}

fn parse_makefile_block(
    dev_id: &str, body: &str, target: &str, subtarget: &str, ctx: &SourceContext, default_pkgs: &[String],
) -> SourceProfile {
    let last_m = |r: &Regex| r.captures_iter(body).last().map(|c| c[1].trim().to_string());
    let soc = last_m(re!(r"SOC\s*[:\+\?]?=\s*([^\n]+)")).map(|s| clean_mk_expr(&s, "")).unwrap_or_default();
    let mut vendor = last_m(re!(r"DEVICE_VENDOR\s*[:\+\?]?=\s*([^\n]+)")).map(|s| clean_mk_expr(&s, &soc)).unwrap_or_default();
    let mut model = last_m(re!(r"DEVICE_MODEL\s*[:\+\?]?=\s*([^\n]+)")).map(|s| clean_mk_expr(&s, &soc)).unwrap_or_default();
    let version = last_m(re!(r"DEVICE_VARIANT\s*[:\+\?]?=\s*([^\n]+)")).map(|s| clean_mk_expr(&s, &soc)).unwrap_or_default();
    let dts = last_m(re!(r"DEVICE_DTS\s*[:\+\?]?=\s*([^\n]+)")).map(|s| clean_mk_expr(&s, &soc)).unwrap_or_default();
    let supp_joined: String = re!(r"SUPPORTED_DEVICES\s*[:\+\?]?=\s*([^\n]+)")
        .captures_iter(body)
        .filter_map(|c| c.get(1).map(|m| m.as_str().trim()))
        .collect::<Vec<_>>()
        .join(" ");
    let supported_devices = clean_mk_expr(&supp_joined, &soc);

    if vendor.is_empty() || vendor.eq_ignore_ascii_case("unknown") || vendor.eq_ignore_ascii_case("generic") {
        let (v_inf, m_inf) = split_vendor_model(dev_id);
        if vendor.is_empty() && v_inf != "Generic" { vendor = v_inf; }
        if model.is_empty() { model = m_inf; }
    }
    if model.is_empty() { model = dev_id.replace('_', " "); }
    vendor = clean_vendor(Some(&vendor));
    if vendor.is_empty() { vendor = "Generic".into(); }

    let pkgs = extract_effective_packages(body, default_pkgs);
    let pkg_str = format!("{} {} {} {}", pkgs.join(" "), dts, soc, body);
    let (mut bands, mut standards, mut chips): (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) = Default::default();
    let (wset, wmeta) = wifi_matcher();
    for idx in wset.matches(&pkg_str).into_iter() {
        bands.extend(wmeta[idx].bands.iter().map(|s| (*s).to_string()));
        standards.extend(wmeta[idx].standards.iter().map(|s| (*s).to_string()));
        chips.extend(wmeta[idx].chips.iter().map(|s| (*s).to_string()));
    }
    if standards.contains("Wi-Fi 7 (802.11be)") {
        let low_s = pkg_str.to_lowercase();
        for (keys, chip) in [
            (&["mt7996", "mt7992", "mt7990", "mt7988", "mt7987"][..], "MediaTek MT7996 / MT7992 (Wi-Fi 7)"),
            (&["qcn9274", "qcn6274", "ath12k", "ipq95", "ipq53"][..], "Qualcomm QCN9274 / IPQ95xx (Wi-Fi 7)"),
            (&["rtl8922"][..], "Realtek RTL8922 (Wi-Fi 7)"),
        ] {
            if keys.iter().any(|x| low_s.contains(x)) { chips.insert(chip.into()); }
        }
    }

    let dev_low = dev_id.to_lowercase();
    if let Some(bcs) = ctx.qca_bdfs.get(&dev_low).or_else(|| ctx.qca_bdfs.get(&dev_low.replace('-', "_"))) {
        for bc in bcs {
            chips.insert(format!("Qualcomm {} (BDF)", bc.to_uppercase()));
            if bc.contains("9274") || bc.contains("9574") {
                bands.extend(["2.4GHz", "5GHz", "6GHz"].map(String::from));
                standards.insert("Wi-Fi 7 (802.11be)".into());
            } else if ["9074", "8074", "6018", "5018"].iter().any(|x| bc.contains(x)) {
                bands.extend(["2.4GHz", "5GHz"].map(String::from));
                standards.insert("Wi-Fi 6 (802.11ax)".into());
            }
        }
    }

    let dts_low = dts.to_lowercase();
    let pts = (!dts_low.is_empty()).then(|| ctx.dts_ports.get(&dts_low)).flatten().or_else(|| {
        [dev_low.clone(), dev_low.replace('_', ","), dev_low.replace('_', "-")].iter().find_map(|aid| ctx.dts_ports.get(aid).or_else(|| ctx.board_net.get(aid)))
    });
    let ethernet_summary = pts.map(|p| format_dts_ethernet_summary(p, target, subtarget, &soc)).unwrap_or_default();
    let usbports = if pkgs.iter().any(|x| x == "kmod-usb3") { "USB 3.0" } else if pkgs.iter().any(|x| x == "kmod-usb2") { "USB 2.0" } else { "" }.into();
    let sataports = if pkgs.iter().any(|x| x == "kmod-ata-ahci") { "SATA" } else { "" }.into();
    let b_low = body.to_lowercase();
    let bootloader = [
        ("tplink-safeloader", "TP-Link Safeloader"), ("u-boot", "U-Boot"), ("uboot", "U-Boot"),
        ("cfe", "Broadcom CFE"), ("eva", "AVM EVA"), ("redboot", "RedBoot"),
    ].iter().find(|(k, _)| b_low.contains(k)).map(|(_, v)| *v).unwrap_or("").into();

    let mut firmware_files = Vec::new();
    for caps in re!(r"IMAGES\s*[:\+\?]?=\s*([^\n]+)").captures_iter(body).chain(re!(r"ARTIFACTS\s*[:\+\?]?=\s*([^\n]+)").captures_iter(body)) {
        for x in caps[1].split_whitespace().filter(|x| !x.starts_with('$')) {
            if !firmware_files.iter().any(|e| e == x) { firmware_files.push(x.to_string()); }
        }
    }

    let releases = sort_releases(ctx.branch_devs.iter().filter(|(_, set)| set.contains(&dev_low)).map(|(r, _)| r.as_str()));
    SourceProfile {
        profile_id: dev_id.into(), brand: vendor, model, version, target: target.into(), subtarget: subtarget.into(),
        packagearchitecture: ctx.target_archs.get(target).cloned().unwrap_or_default(),
        cpu: soc, ethernet_summary, usbports, sataports, bootloader,
        buttoncount: (!dts_low.is_empty()).then(|| ctx.dts_buttons.get(&dts_low).cloned()).flatten().unwrap_or_default(),
        firmware_files, dts, supported_devices,
        wifi_bands: bands.into_iter().collect(), wifi_standards: standards.into_iter().collect(), wifi_chips: chips.into_iter().collect(),
        releases,
    }
}

fn parse_target_subtarget(norm_path: &str) -> (&str, String) {
    let parts: Vec<&str> = norm_path.split('/').collect();
    let tgt_idx = parts.iter().position(|&x| x == "linux").map(|i| i + 1).unwrap_or(0);
    let tgt = parts.get(tgt_idx).copied().unwrap_or("");
    let bname = parts.last().copied().unwrap_or("");
    let sub = if bname == "Makefile" {
        if parts.len() > tgt_idx + 3 { parts[tgt_idx + 1].to_string() } else { "generic".into() }
    } else {
        bname.trim_end_matches(".mk").to_string()
    };
    (tgt, sub)
}

fn parse_makefile_content(
    raw: &str, target: &str, subtarget: &str, ctx: &SourceContext, allowed_ids: Option<&HashSet<String>>,
) -> Vec<(String, SourceProfile)> {
    let content = join_mk_lines(raw);
    let mut raw_blocks = HashMap::new();
    let mut order = Vec::new();
    for caps in re!(r"(?s)define Device/([a-zA-Z0-9_\-\.]+)(.*?)endef").captures_iter(&content) {
        let id = caps[1].to_string();
        order.push(id.clone());
        raw_blocks.insert(id, caps[2].to_string());
    }
    let local: Option<HashSet<String>> = allowed_ids.is_none().then(|| {
        re!(r"TARGET_DEVICES\s*\+?=\s*([^\n#]+)")
            .captures_iter(&content)
            .flat_map(|c| c[1].split_whitespace().map(str::to_string).collect::<Vec<_>>())
            .filter(|t| !t.starts_with('$'))
            .map(|t| t.trim().to_lowercase())
            .collect()
    });
    let default_pkgs = ctx.default_packages(target, subtarget);
    order.into_iter().filter_map(|dev_id| {
        let low = dev_id.to_lowercase();
        let keep = allowed_ids.map(|a| a.contains(&low)).unwrap_or_else(|| local.as_ref().map(|l| l.contains(&low)).unwrap_or(false));
        keep.then(|| {
            let body = resolve_device_block(&dev_id, &raw_blocks, 0);
            (low, parse_makefile_block(&dev_id, &body, target, subtarget, ctx, &default_pkgs))
        })
    }).collect()
}

fn collect_source_profiles(min_ver: ReleaseVersion) -> BTreeMap<String, SourceProfile> {
    let mut qca_bdfs: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(entries) = fs::read_dir("firmware_qca-wireless") {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(c) = re!(r"^board-([a-zA-Z0-9_\-]+)\.([a-zA-Z0-9_\-]+)").captures(&name) {
                qca_bdfs.entry(c[1].to_lowercase()).or_default().push(c[2].to_string());
            }
        }
    }

    let tree = scan_linux_tree();
    let release_branches = list_local_release_refs(Some(min_ver));

    let ((mk_contents, branch_scans), ((dts_ports, dts_buttons), (board_net, (target_archs, target_defaults)))) = rayon::join(
        || rayon::join(
            || tree.image_mks.par_iter().filter_map(|p| {
                let norm = p.to_string_lossy().replace('\\', "/");
                let (tgt, sub) = parse_target_subtarget(&norm);
                (!tgt.is_empty()).then(|| read_lossy(p).map(|raw| (tgt.to_string(), sub, raw))).flatten()
            }).collect::<Vec<_>>(),
            || release_branches.par_iter().map(|(ver, rref)| {
                let (mut devs, mut file_lines) = (HashSet::new(), Vec::new());
                if let Ok(out) = run_git(&["-C", "openwrt", "grep", "TARGET_DEVICES", rref, "--", "target/linux/*/image/*.mk", "target/linux/*/*/image/*.mk", "target/linux/*/image/Makefile", "target/linux/*/*/image/Makefile"]) {
                    for line in out.lines() {
                        if let Some(c) = re!(r"TARGET_DEVICES\s*[:\+\?]?=\s*([^\n#]+)").captures(line) {
                            devs.extend(c[1].split_whitespace().filter(|t| !t.starts_with('$') && !t.starts_with('\\')).map(|t| t.trim().to_lowercase()));
                        }
                        let mut segs = line.splitn(3, ':');
                        if let (Some(_), Some(fp), Some(rhs)) = (segs.next(), segs.next(), segs.next()) {
                            file_lines.push((fp.to_string(), rhs.to_string()));
                        }
                    }
                }
                (ver.to_string(), rref.clone(), devs, file_lines)
            }).collect::<Vec<_>>(),
        ),
        || rayon::join(
            || parse_dts_ports_and_buttons(&tree.dts_files),
            || rayon::join(|| parse_board_network(&tree.net_files), || parse_target_metadata(&tree.target_mks)),
        ),
    );

    let snapshot_devs: HashSet<String> = mk_contents.par_iter().flat_map_iter(|(_, _, raw)| {
        re!(r"TARGET_DEVICES\s*[:\+\?]?=\s*([^\n#]+)").captures_iter(raw).flat_map(|c| {
            c[1].split_whitespace().filter(|t| !t.starts_with('$') && !t.starts_with('\\')).map(|t| t.trim().to_lowercase()).collect::<Vec<_>>()
        }).collect::<Vec<_>>()
    }).collect();

    let mut branch_devs: BTreeMap<String, HashSet<String>> = BTreeMap::from([("SNAPSHOT".into(), snapshot_devs)]);
    for (ver, _, devs, _) in &branch_scans { branch_devs.insert(ver.clone(), devs.clone()); }
    let ctx = SourceContext { branch_devs, dts_ports, board_net, target_archs, dts_buttons, qca_bdfs, target_defaults };

    let summary: Vec<String> = sort_releases(ctx.branch_devs.keys()).into_iter()
        .map(|k| format!("{} ({})", k, ctx.branch_devs.get(&k).map(|s| s.len()).unwrap_or(0))).collect();
    println!("Active {}+ releases: {}", min_ver, summary.join(", "));

    let mut profiles: BTreeMap<String, SourceProfile> = BTreeMap::new();
    let mainline_chunks: Vec<Vec<(String, SourceProfile)>> = mk_contents.par_iter()
        .map(|(tgt, sub, raw)| parse_makefile_content(raw, tgt, sub, &ctx, None))
        .collect();
    for chunk in mainline_chunks {
        for (k, v) in chunk { profiles.insert(k, v); }
    }

    // Parse profiles unique to older active release branches in parallel
    for (rel_str, rel_ref, bset, file_lines) in branch_scans {
        let missing: HashSet<String> = bset.into_iter().filter(|k| !profiles.contains_key(k)).collect();
        if missing.is_empty() { continue; }
        let needed: Vec<String> = file_lines.into_iter()
            .filter(|(_, rhs)| rhs.split_whitespace().any(|t| missing.contains(&t.trim().to_lowercase())))
            .map(|(fp, _)| fp)
            .collect::<BTreeSet<_>>().into_iter().collect();

        let chunks: Vec<Vec<(String, SourceProfile)>> = needed.par_iter().filter_map(|fpath| {
            let raw = run_git(&["-C", "openwrt", "show", &format!("{}:{}", rel_ref, fpath)]).ok()?;
            let (tgt, sub) = parse_target_subtarget(fpath);
            Some(parse_makefile_content(&raw, tgt, &sub, &ctx, Some(&missing)))
        }).collect();

        for chunk in chunks {
            for (low, mut p) in chunk {
                if !profiles.contains_key(&low) {
                    if !p.releases.contains(&rel_str) {
                        p.releases.push(rel_str.clone());
                        p.releases = sort_releases(&p.releases);
                    }
                    profiles.insert(low, p);
                }
            }
        }
    }

    println!("Collected {} verified source profiles.", profiles.len());
    profiles
}

pub fn derive_toh_wifi(entry: &Map<String, Value>) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
    let get_s = |k: &str| entry.get(k).and_then(|v| v.as_str()).unwrap_or("");
    let (w24, w50, w600, w60) = (get_s("wlan24ghz").to_lowercase(), get_s("wlan50ghz").to_lowercase(), get_s("wlan600ghz").to_lowercase(), get_s("wlan60ghz").to_lowercase());
    let (hw, drv) = (get_s("wlanhardware").trim(), get_s("wlandriver").trim());
    let (mut bands, mut standards, mut chips): (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) = Default::default();

    for (val, label) in [(&w24, "2.4GHz"), (&w50, "5GHz"), (&w600, "6GHz"), (&w60, "60GHz")] {
        if !val.is_empty() && !matches!(val.as_str(), "-" | "no" | "none") {
            bands.insert(label.to_string());
        }
    }
    let combined = format!("{} {} {} {} {}", w24, w50, w600, hw, drv).to_lowercase();
    if w24.contains("be") || w50.contains("be") || w600.contains("be") || combined.contains("802.11be") || combined.contains("ath12k") || combined.contains("mt7996") || combined.contains("mt7992") {
        standards.insert("Wi-Fi 7 (802.11be)".into());
    }
    if w24.contains("ax") || w50.contains("ax") || w600.contains("ax") || combined.contains("802.11ax") || combined.contains("ath11k") || combined.contains("mt7915") || combined.contains("mt798") {
        standards.insert(if bands.contains("6GHz") { "Wi-Fi 6/6E (802.11ax)" } else { "Wi-Fi 6 (802.11ax)" }.into());
    }
    if w50.contains("ac") || combined.contains("802.11ac") || combined.contains("ath10k") {
        standards.insert("Wi-Fi 5 (802.11ac)".into());
    }
    if w24.contains("b/g/n") || w24.contains("g/n") || w24.contains('n') || combined.contains("802.11n") {
        standards.insert("Wi-Fi 4 (802.11n)".into());
    }
    // Invariant guard: non-empty wifi_standards always implies non-empty wifi_bands
    if !standards.is_empty() && bands.is_empty() {
        if standards.contains("Wi-Fi 7 (802.11be)") {
            bands.extend(["2.4GHz", "5GHz", "6GHz"].map(String::from));
        } else if standards.iter().any(|s| s.contains("Wi-Fi 6") || s.contains("Wi-Fi 5")) {
            bands.extend(["2.4GHz", "5GHz"].map(String::from));
        } else {
            bands.insert("2.4GHz".into());
        }
    }
    if !is_empty_value(hw) {
        for part in re!(r"[,;]+").split(hw).map(str::trim).filter(|p| !is_empty_value(p)) {
            chips.insert(part.to_string());
        }
    }
    (bands, standards, chips)
}

fn get_str<'a>(m: &'a Map<String, Value>, k: &str) -> &'a str {
    m.get(k).and_then(|v| v.as_str()).unwrap_or("")
}

fn build_toh_first_catalog(
    source_profiles: &BTreeMap<String, SourceProfile>, toh_file: &str, min_ver: ReleaseVersion,
) -> Result<Vec<Map<String, Value>>> {
    let raw = fs::read_to_string(toh_file).with_context(|| format!("{} not found! Run `openwrt-devices sync` first.", toh_file))?;
    let mut toh: Value = serde_json::from_str(&raw)?;
    let cols: Vec<String> = toh.get("columns").and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let entries = match toh.get_mut("entries").map(Value::take) {
        Some(Value::Array(a)) => a,
        _ => Vec::new(),
    };
    println!("Loaded {} entries ({} columns) from {}.", entries.len(), cols.len(), toh_file);

    let mut norm_lookup: HashMap<String, &SourceProfile> = HashMap::with_capacity(source_profiles.len() * 4);
    for (k, prof) in source_profiles {
        norm_lookup.insert(k.clone(), prof);
        norm_lookup.insert(k.replace('-', "_"), prof);
        norm_lookup.insert(k.replace('_', "-"), prof);
        for sdev in prof.supported_devices.split_whitespace() {
            norm_lookup.insert(sdev.to_lowercase().replace(',', "_"), prof);
        }
    }

    let mut seen_ids: HashSet<String> = HashSet::with_capacity(entries.len() + 512);
    let mut unique_id = |base_id: &str| -> String {
        let cand = sanitize_id_slug(base_id);
        if seen_ids.insert(cand.clone()) { return cand; }
        for idx in 2u32.. {
            let next = format!("{}_v{}", cand, idx);
            if seen_ids.insert(next.clone()) { return next; }
        }
        unreachable!()
    };

    let mut matched_keys: HashSet<String> = HashSet::new();
    let mut catalog: Vec<Map<String, Value>> = Vec::with_capacity(entries.len());

    let set_arr = |m: &mut Map<String, Value>, k: &str, vals: Vec<String>| {
        if !vals.is_empty() { m.insert(k.into(), Value::Array(vals.into_iter().map(Value::String).collect())); }
    };
    let set_non_empty = |m: &mut Map<String, Value>, k: &str, v: &str| {
        if !v.is_empty() { m.insert(k.into(), Value::String(v.into())); }
    };

    for row_val in entries {
        let Value::Array(row) = row_val else { continue };
        let mut entry = Map::new();
        for (idx, col) in cols.iter().enumerate() {
            let Some(rv) = row.get(idx).filter(|v| !v.is_null()) else { continue };
            let to_s = |x: &Value| x.as_str().map(str::trim).map(str::to_string).unwrap_or_else(|| x.to_string().trim().to_string());
            let val = match rv {
                Value::Array(arr) => {
                    let cleaned: Vec<String> = arr.iter().map(to_s).filter(|s| !is_empty_value(s)).collect();
                    if cleaned.is_empty() { continue; }
                    cleaned.join(", ")
                }
                _ => {
                    let s = to_s(rv);
                    if is_empty_value(&s) { continue; }
                    s
                }
            };
            entry.insert(col.clone(), Value::String(val));
        }

        let (tgt, sub, did) = (get_str(&entry, "target").to_lowercase(), get_str(&entry, "subtarget").to_lowercase(), get_str(&entry, "deviceid").to_lowercase());
        let mut matched: Option<&SourceProfile> = None;

        for ucol in ["firmwareopenwrtupgradeurl", "firmwareopenwrtinstallurl", "firmwareopenwrtsnapshotupgradeurl", "firmwareopenwrtsnapshotinstallurl"] {
            let fname = get_str(&entry, ucol).rsplit('/').next().unwrap_or("");
            if let Some(slug) = extract_profile_from_url(fname, &tgt, &sub) {
                if let Some(&p) = norm_lookup.get(&slug) { matched = Some(p); break; }
            }
        }
        if matched.is_none() && !did.is_empty() {
            let short = did.split_once(':').map(|(_, r)| r).unwrap_or(&did);
            for cand in [short.to_string(), short.replace('_', "-"), did.replace(':', "_")] {
                if let Some(&p) = norm_lookup.get(&cand) { matched = Some(p); break; }
            }
        }
        if matched.is_none() {
            let bm = format!("{}_{}", get_str(&entry, "brand"), get_str(&entry, "model")).to_lowercase().replace(' ', "_");
            matched = norm_lookup.get(&bm).copied();
        }

        let (toh_rels, _) = parse_toh_releases(get_str(&entry, "supportedcurrentrel"), min_ver);
        let merged_rels = sort_releases(toh_rels.into_iter().chain(matched.map(|p| p.releases.clone()).unwrap_or_default()));
        if merged_rels.is_empty() { continue; }
        if let Some(p) = matched { matched_keys.insert(p.profile_id.to_lowercase()); }

        let mut dev = entry;
        let base_id = matched.map(|p| p.profile_id.as_str()).unwrap_or_else(|| did.split_once(':').map(|(_, r)| r).unwrap_or(&did));
        dev.insert("id".into(), Value::String(unique_id(base_id)));

        let cb = clean_vendor(dev.get("brand").and_then(|v| v.as_str()));
        let brand = if !cb.is_empty() { cb } else { matched.map(|p| p.brand.clone()).unwrap_or_else(|| "Unknown".into()) };
        dev.insert("brand".into(), Value::String(brand));
        set_arr(&mut dev, "releases", merged_rels);
        dev.insert("data_source".into(), Value::String(if matched.is_some() { "toh+source" } else { "toh" }.into()));

        if let Some(dp) = dev.get("devicepage").and_then(|v| v.as_str()).filter(|s| !s.is_empty() && !s.starts_with("http")).map(str::to_string) {
            dev.insert("devicepage".into(), Value::String(format!("https://openwrt.org/toh/{}", dp.replace("toh:", ""))));
        }

        let mut eth = format_toh_ethernet_summary(&dev);
        if eth.is_empty() { if let Some(p) = matched { eth = p.ethernet_summary.clone(); } }
        set_non_empty(&mut dev, "ethernet_summary", &eth);

        let (mut bands, mut standards, mut chips) = derive_toh_wifi(&dev);
        if let Some(p) = matched {
            bands.extend(p.wifi_bands.iter().cloned());
            standards.extend(p.wifi_standards.iter().cloned());
            chips.extend(p.wifi_chips.iter().cloned());
        }
        set_arr(&mut dev, "wifi_bands", bands.into_iter().collect());
        set_arr(&mut dev, "wifi_standards", standards.into_iter().collect());
        set_arr(&mut dev, "wifi_chips", chips.into_iter().collect());

        if let Some(p) = matched {
            for (k, v) in p.extra_str_fields() {
                if get_str(&dev, k).is_empty() && !v.is_empty() { dev.insert(k.into(), Value::String(v.into())); }
            }
            set_arr(&mut dev, "firmware_files", p.firmware_files.clone());
            set_non_empty(&mut dev, "dts", &p.dts);
            set_non_empty(&mut dev, "supported_devices", &p.supported_devices);
        }

        if !dev.contains_key("firmware_files") {
            let mut fw = Vec::new();
            for ucol in ["firmwareopenwrtupgradeurl", "firmwareopenwrtinstallurl"] {
                if let Some(f) = get_str(&dev, ucol).rsplit('/').next().filter(|s| !s.is_empty()) {
                    if !fw.iter().any(|x| x == f) { fw.push(f.to_string()); }
                }
            }
            set_arr(&mut dev, "firmware_files", fw);
        }
        catalog.push(dev);
    }

    let mut source_only = 0usize;
    for (k, p) in source_profiles {
        if matched_keys.contains(k) || p.releases.is_empty() { continue; }
        let mut dev = Map::new();
        for (k, v) in [("id", unique_id(&p.profile_id)), ("deviceid", p.profile_id.clone()), ("brand", p.brand.clone()), ("model", p.model.clone()), ("data_source", "source".into())] {
            dev.insert(k.into(), Value::String(v));
        }
        for (k, v) in p.extra_str_fields() { set_non_empty(&mut dev, k, v); }
        for (k, v) in [("version", &p.version), ("ethernet_summary", &p.ethernet_summary), ("dts", &p.dts), ("supported_devices", &p.supported_devices)] {
            set_non_empty(&mut dev, k, v);
        }
        set_arr(&mut dev, "releases", p.releases.clone());
        set_arr(&mut dev, "firmware_files", p.firmware_files.clone());
        set_arr(&mut dev, "wifi_bands", p.wifi_bands.clone());
        set_arr(&mut dev, "wifi_standards", p.wifi_standards.clone());
        set_arr(&mut dev, "wifi_chips", p.wifi_chips.clone());
        catalog.push(dev);
        source_only += 1;
    }

    println!("Built ToH-first catalog: {} total devices ({} from ToH, {} active source-only).", catalog.len(), catalog.len() - source_only, source_only);
    Ok(catalog)
}

pub fn build_and_write_catalog() -> Result<String> {
    let min_ver = resolve_min_openwrt_release(None, "versions.json").unwrap_or(ReleaseVersion(0, 0));
    let source_profiles = collect_source_profiles(min_ver);
    let mut devices = build_toh_first_catalog(&source_profiles, "toh.json", min_ver)?;

    devices.sort_by(|a, b| {
        let key = |d: &Map<String, Value>| (
            d.get("brand").and_then(|v| v.as_str()).unwrap_or("").to_lowercase(),
            d.get("model").and_then(|v| v.as_str()).unwrap_or("").to_lowercase(),
            d.get("id").and_then(|v| v.as_str()).unwrap_or("").to_lowercase(),
        );
        key(a).cmp(&key(b))
    });

    let (mut vendors, mut targets, mut socs, mut rel_counts) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::<String, usize>::new());
    let mut wifi_stats = BTreeMap::from([("Wi-Fi 8", 0usize), ("Wi-Fi 7", 0), ("Wi-Fi 6/6E", 0), ("Wi-Fi 5", 0), ("Wi-Fi 4", 0), ("Dual-Band", 0), ("Tri-Band", 0)]);
    let mut latest_patches: BTreeMap<String, String> = parse_versions_json("versions.json").1.into_iter()
        .filter(|(s, _)| parse_ver_pair(s).map(|v| v >= min_ver).unwrap_or(false))
        .collect();
    let parse_parts = |s: &str| -> Vec<u32> { s.split('.').filter_map(|x| x.parse().ok()).collect() };
    let (mut toh_backed, mut source_only) = (0usize, 0usize);

    for d in &devices {
        *vendors.entry(if get_str(d, "brand").is_empty() { "Unknown" } else { get_str(d, "brand") }.to_string()).or_insert(0) += 1;
        let t_full = format!("{}/{}", get_str(d, "target"), get_str(d, "subtarget")).trim_matches('/').to_string();
        if !t_full.is_empty() { *targets.entry(t_full).or_insert(0) += 1; }
        if !get_str(d, "cpu").is_empty() { *socs.entry(get_str(d, "cpu").to_string()).or_insert(0) += 1; }
        if get_str(d, "data_source").contains("toh") { toh_backed += 1; } else if get_str(d, "data_source") == "source" { source_only += 1; }

        let st: String = d.get("wifi_standards").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ")).unwrap_or_default();
        for (needle, key) in [("Wi-Fi 8", "Wi-Fi 8"), ("Wi-Fi 7", "Wi-Fi 7"), ("Wi-Fi 6", "Wi-Fi 6/6E"), ("Wi-Fi 5", "Wi-Fi 5"), ("Wi-Fi 4", "Wi-Fi 4")] {
            if st.contains(needle) { *wifi_stats.get_mut(key).unwrap() += 1; break; }
        }
        let bands: Vec<&str> = d.get("wifi_bands").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
        if bands.contains(&"6GHz") || bands.len() >= 3 { *wifi_stats.get_mut("Tri-Band").unwrap() += 1; }
        else if bands.len() == 2 || (bands.contains(&"2.4GHz") && bands.contains(&"5GHz")) { *wifi_stats.get_mut("Dual-Band").unwrap() += 1; }

        if let Some(a) = d.get("releases").and_then(|x| x.as_array()) {
            for r in a.iter().filter_map(|x| x.as_str()) { *rel_counts.entry(r.to_string()).or_insert(0) += 1; }
        }
        if !get_str(d, "supportedcurrentrel").is_empty() {
            for (series, full_ver) in parse_toh_releases(get_str(d, "supportedcurrentrel"), min_ver).1 {
                if latest_patches.get(&series).map(|p| parse_parts(&full_ver) > parse_parts(p)).unwrap_or(true) {
                    latest_patches.insert(series, full_ver);
                }
            }
        }
    }

    let active_releases = sort_releases(rel_counts.keys());
    let release_counts: Map<String, Value> = active_releases.iter().map(|r| (r.clone(), json!(rel_counts[r]))).collect();

    let top_n = |m: HashMap<String, usize>, n: usize| -> Vec<Value> {
        let mut items: Vec<_> = m.into_iter().collect();
        items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        items.into_iter().take(n).map(|(k, v)| json!([k, v])).collect()
    };

    let output = json!({
        "metadata": {
            "generated_at": Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            "schema": "toh-first-v2",
            "openwrt_min_version": min_ver.to_string(),
            "active_releases": active_releases,
            "latest_patch_releases": latest_patches,
            "release_counts": release_counts,
            "total_devices": devices.len(),
            "total_toh_backed": toh_backed,
            "total_source_only": source_only,
            "total_vendors": vendors.len(),
            "total_targets": targets.len(),
            "total_wifi8_supported": wifi_stats["Wi-Fi 8"],
            "total_wifi7_supported": wifi_stats["Wi-Fi 7"],
            "total_wifi6_supported": wifi_stats["Wi-Fi 6/6E"],
            "total_wifi5_supported": wifi_stats["Wi-Fi 5"],
            "wifi_generation_distribution": wifi_stats,
            "top_vendors": top_n(vendors, 25),
            "top_targets": top_n(targets, 20),
            "top_socs": top_n(socs, 20),
        },
        "devices": devices.into_iter().map(Value::Object).collect::<Vec<_>>(),
    });

    let serialized = serde_json::to_string(&output)?;
    fs::write("openwrt_devices.json", &serialized)?;
    println!("Successfully generated openwrt_devices.json ({:.2} MB) with {} devices.", serialized.len() as f64 / 1_048_576.0, output["devices"].as_array().map(|a| a.len()).unwrap_or(0));
    Ok(serialized)
}
