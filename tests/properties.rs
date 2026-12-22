use openwrt_devices::catalog::{
    derive_toh_wifi, extract_profile_from_url, parse_toh_releases, sanitize_id_slug, sort_releases,
};
use openwrt_devices::export::generate_html_from_json_str;
use openwrt_devices::sync::{parse_versions_json, ReleaseVersion};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::Command;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn range(&mut self, lo: u32, hi_inclusive: u32) -> u32 {
        lo + (self.next() % (hi_inclusive - lo + 1) as u64) as u32
    }
    fn choose<'a, T>(&mut self, slice: &'a [T]) -> &'a T {
        &slice[(self.next() as usize) % slice.len()]
    }
}

#[test]
fn prop_sort_releases_idempotent_and_snapshot_last() {
    let mut rng = Rng(42);
    let minors = [1u32, 2, 3, 5, 6, 7, 10, 12];
    for _ in 0..150 {
        let len = rng.range(0, 14);
        let mut sample = Vec::new();
        for _ in 0..len {
            match rng.range(0, 5) {
                0 => sample.push("SNAPSHOT".into()),
                1 => sample.push("rc1".into()),
                _ => sample.push(format!("{}.{}", rng.range(9, 30), rng.choose(&minors))),
            }
        }
        let out1 = sort_releases(&sample);
        let out2 = sort_releases(&out1);
        assert_eq!(out1, out2, "sort_releases must be idempotent");
        assert_eq!(out1.len(), out1.iter().collect::<HashSet<_>>().len(), "must deduplicate");
        if out1.iter().any(|r| r == "SNAPSHOT") {
            assert_eq!(out1.last().map(|s| s.as_str()), Some("SNAPSHOT"), "SNAPSHOT must be strictly last");
        }
        let numeric: Vec<(u32, u32)> = out1.iter().filter_map(|r| {
            let (a, b) = r.split_once('.')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        }).collect();
        let mut expected = numeric.clone();
        expected.sort_by(|a, b| b.cmp(a));
        assert_eq!(numeric, expected, "numeric releases must be descending (e.g. 25.12 > 9.10)");
    }
}

#[test]
fn prop_parse_toh_releases_cutoff_and_numeric_patch_max() {
    let mut rng = Rng(123);
    let minors = [2u32, 3, 5, 10, 12];
    for _ in 0..150 {
        let min_ver = ReleaseVersion(rng.range(21, 26), *rng.choose(&minors));
        let mut tokens = Vec::new();
        for _ in 0..rng.range(1, 6) {
            tokens.push(format!("{}.{}.{}", rng.range(18, 28), rng.choose(&minors), rng.range(0, 15)));
        }
        let has_snap = rng.range(0, 1) == 1;
        if has_snap { tokens.push("snapshot".into()); }
        let (rels, patches) = parse_toh_releases(&tokens.join(", "), min_ver);
        for r in &rels {
            if r != "SNAPSHOT" {
                let (a, b) = r.split_once('.').unwrap();
                assert!(ReleaseVersion(a.parse().unwrap(), b.parse().unwrap()) >= min_ver);
            }
        }
        assert_eq!(has_snap, rels.iter().any(|r| r == "SNAPSHOT"));
        for (series, full_ver) in patches {
            assert!(full_ver.starts_with(&format!("{}.", series)));
        }
    }
    // Numeric patch comparison regression: 24.10.10 > 24.10.9 (not lexicographical)
    let (_, patches) = parse_toh_releases("24.10.9, 24.10.10, 24.10.2", ReleaseVersion(24, 10));
    assert_eq!(patches.get("24.10").map(|s| s.as_str()), Some("24.10.10"));
}

#[test]
fn prop_dynamic_versions_json_resolution_and_fallback() {
    let mut rng = Rng(99);
    let minors = [3u32, 5, 10, 12];
    let tmp = tempfile::tempdir().unwrap();
    for i in 0..60 {
        let old_maj = rng.range(22, 27);
        let old_min = *rng.choose(&minors);
        let st_maj = old_maj + 1;
        let st_min = *rng.choose(&minors);
        let vpath = tmp.path().join("versions.json");
        let old_str = if i % 3 == 0 { String::new() } else { format!("{}.{}.4", old_maj, old_min) };
        let payload = json!({
            "stable_version": format!("{}.{}.1", st_maj, st_min),
            "oldstable_version": old_str,
            "upcoming_version": ""
        });
        fs::write(&vpath, payload.to_string()).unwrap();
        let (min_ver, patches) = parse_versions_json(vpath.to_str().unwrap());
        let expected = if i % 3 == 0 { ReleaseVersion(st_maj, st_min) } else { ReleaseVersion(old_maj, old_min) };
        assert_eq!(min_ver, Some(expected));
        assert_eq!(patches.get(&format!("{}.{}", st_maj, st_min)).map(|s| s.as_str()), Some(format!("{}.{}.1", st_maj, st_min).as_str()));
    }
}

#[test]
fn prop_sanitize_id_slug_always_safe() {
    let re_id = Regex::new(r"^[a-z0-9][a-z0-9._-]*$").unwrap();
    let alphabet = ['a', 'Z', '0', '9', '_', '-', '.', '/', ':', ' ', '!', '@', '中'];
    let mut rng = Rng(777);
    // Explicit counterexamples that previously broke leading [a-z0-9]
    for edge in ["", "...", "---", "___", ".hidden", "-dash", "._-foo", "TP-Link Archer C7/v2"] {
        let slug = sanitize_id_slug(edge);
        assert!(re_id.is_match(&slug), "Edge case {:?} produced unsafe slug {:?}", edge, slug);
    }
    for _ in 0..300 {
        let len = rng.range(0, 32) as usize;
        let raw: String = (0..len).map(|_| *rng.choose(&alphabet)).collect();
        let slug = sanitize_id_slug(&raw);
        assert!(re_id.is_match(&slug), "Input {:?} produced unsafe slug {:?}", raw, slug);
    }
}

#[test]
fn prop_derive_toh_wifi_standards_implies_bands() {
    let mut rng = Rng(2026);
    let band_vals = ["", "-", "no", "none", "b/g/n", "a/n/ac", "ax", "be"];
    let hw_vals = ["", "MediaTek MT7996", "Qualcomm QCN9274", "MediaTek MT7986", "QCA9880"];
    let drv_vals = ["", "ath12k", "ath11k", "ath10k", "mt76", "ath9k"];
    for _ in 0..200 {
        let mut m = Map::new();
        m.insert("wlan24ghz".into(), json!(rng.choose(&band_vals)));
        m.insert("wlan50ghz".into(), json!(rng.choose(&band_vals)));
        m.insert("wlan600ghz".into(), json!(rng.choose(&band_vals)));
        m.insert("wlanhardware".into(), json!(rng.choose(&hw_vals)));
        m.insert("wlandriver".into(), json!(rng.choose(&drv_vals)));
        let (bands, standards, _) = derive_toh_wifi(&m);
        if !standards.is_empty() {
            assert!(!bands.is_empty(), "Counterexample: standards={:?} but bands empty for {:?}", standards, m);
        }
    }
}

#[test]
fn prop_extract_profile_from_url_matches_reference_regex() {
    let mut rng = Rng(31415);
    let targets = ["mediatek", "ath79", "ramips", "ipq807x", "x86"];
    let subs = ["", "filogic", "generic", "mt7621", "64"];
    let slugs = ["bananapi_bpi-r4", "tplink_archer-c7-v5", "xiaomi_mi-router-4a-gigabit", "glinet_gl-mt6000"];
    let suffixes = ["squashfs-sysupgrade.bin", "initramfs-kernel.bin", "ext4-sdcard.img.gz", "factory.bin"];
    for _ in 0..200 {
        let tgt = *rng.choose(&targets);
        let sub = *rng.choose(&subs);
        let actual_sub = if sub.is_empty() { "generic" } else { sub };
        let slug = *rng.choose(&slugs);
        let suf = *rng.choose(&suffixes);
        let fname = format!("openwrt-25.12.0-{}-{}-{}-{}", tgt, actual_sub, slug, suf);
        let actual = extract_profile_from_url(&fname, tgt, sub);
        assert_eq!(actual.as_deref(), Some(slug), "Mismatch on fname={} tgt={} sub={}", fname, tgt, sub);
    }
}

#[test]
fn prop_export_html_script_escape_and_no_double_expand() {
    let tmp = tempfile::tempdir().unwrap();
    let tpl = tmp.path().join("tpl.html");
    let out = tmp.path().join("out.html");
    fs::write(&tpl, "<script>const D = __EMBEDDED_JSON__;</script>").unwrap();
    let hostile = json!({"note": "</script><img src=x onerror=alert(1)>", "marker": "__DATA_JSON__"}).to_string();
    generate_html_from_json_str(&hostile, out.to_str().unwrap(), tpl.to_str().unwrap()).unwrap();
    let rendered = fs::read_to_string(&out).unwrap();
    assert_eq!(rendered.matches("</script>").count(), 1, "JSON </script> must be escaped");
    assert_eq!(rendered.matches("__DATA_JSON__").count(), 1, "Secondary placeholder inside JSON must not be re-expanded");
}

#[test]
fn prop_template_flash_formatting_and_no_duplicate_usb() {
    let html = fs::read_to_string("template.html").expect("template.html must exist");
    assert!(html.contains(r#"<html lang="en" data-theme="dark">"#), "HTML must default to English and dark theme");
    assert!(html.contains("localStorage.getItem('openwrt_db_lang') || 'en'"));
    assert!(html.contains("localStorage.getItem('openwrt_db_theme') || 'dark'"));
    assert!(!html.contains("formatUsbLabel(usb) || storage"), "Duplicate USB fallback must stay removed");
    assert!(html.contains(r#"<span class="material-symbols-outlined spec-icon">storage</span>"#));
    assert!(html.contains(r#"id="ui-footer-updated""#));

    let node_bin = if Path::new("/opt/homebrew/bin/node").exists() { "/opt/homebrew/bin/node" } else { "node" };
    if Command::new(node_bin).arg("--version").output().is_ok() {
        let f_size = Regex::new(r"(?s)function formatSizeMb\(val\)\s*\{.*?\n\s*\}").unwrap().find(&html).unwrap().as_str();
        let f_usb = Regex::new(r"(?s)function formatUsbLabel\(val\)\s*\{.*?\n\s*\}").unwrap().find(&html).unwrap().as_str();
        let js = format!(
            r#"{f_size}
{f_usb}
const assert = require('assert');
// Concrete bug regressions
assert.strictEqual(formatSizeMb('128'), '128 MB');
assert.strictEqual(formatSizeMb('128NAND'), '128 MB NAND');
assert.strictEqual(formatSizeMb('128NAND, eMMC, microSD'), '128 MB NAND, eMMC, microSD');
assert.strictEqual(formatSizeMb('8192eMMC'), '8192 MB eMMC');
assert.strictEqual(formatSizeMb('8192 (eMMC)'), '8192 (eMMC)');
assert.strictEqual(formatUsbLabel('1x 3.0'), 'USB 1x 3.0');
assert.strictEqual(formatUsbLabel('USB 3.0'), 'USB 3.0');
assert.strictEqual(formatUsbLabel(''), '');
// Property checks across generated sizes & USB labels
for (const n of [4, 8, 16, 32, 64, 128, 256, 512, 1024, 4096, 8192]) {{
  for (const s of ['', 'NAND', 'NOR', 'eMMC', ' (eMMC)', 'NAND, eMMC, microSD']) {{
    const out = formatSizeMb(String(n) + s);
    assert(!out.includes('MB MB'), 'Double MB: ' + out);
    assert(out.includes(String(n)), 'Lost size: ' + out);
  }}
}}
for (const u of ['1x 2.0', '1x 3.0', '2x 3.0', 'USB 2.0', 'USB 3.0', '1x 2.0, 1x 3.0']) {{
  const out = formatUsbLabel(u);
  assert(out.startsWith('USB '), 'Must start with USB: ' + out);
  assert(!out.includes('USB USB'), 'No double USB: ' + out);
}}
"#
        );
        let out = Command::new(node_bin).args(["-e", &js]).output().unwrap();
        assert!(out.status.success(), "Node JS check failed: {}", String::from_utf8_lossy(&out.stderr));
    }
}

#[test]
fn inv_generated_catalog_and_html_invariants() {
    assert!(Path::new("openwrt_devices.json").exists(), "openwrt_devices.json missing — run `openwrt-devices all --skip-sync` first");
    let cat: Value = serde_json::from_str(&fs::read_to_string("openwrt_devices.json").unwrap()).unwrap();
    let meta = cat["metadata"].as_object().unwrap();
    let devs = cat["devices"].as_array().unwrap();

    assert!(Path::new("openwrt_devices.html").exists());
    assert!(fs::metadata("openwrt_devices.html").unwrap().len() > 100_000);
    assert_eq!(devs.len() as u64, meta["total_devices"].as_u64().unwrap());
    assert_eq!(
        meta["total_toh_backed"].as_u64().unwrap() + meta["total_source_only"].as_u64().unwrap(),
        meta["total_devices"].as_u64().unwrap(),
        "data_source partition invariant"
    );

    let re_id = Regex::new(r"^[a-z0-9][a-z0-9._-]*$").unwrap();
    let mut ids = HashSet::new();
    let min_parts: Vec<u32> = meta["openwrt_min_version"].as_str().unwrap().split('.').map(|x| x.parse().unwrap()).collect();
    let min_ver = (min_parts[0], min_parts[1]);

    for d in devs {
        let obj = d.as_object().unwrap();
        let id = obj["id"].as_str().unwrap();
        assert!(ids.insert(id.to_string()), "Duplicate id: {}", id);
        assert!(re_id.is_match(id), "Unsafe id slug: {}", id);
        assert!(!obj.contains_key("device_packages"), "Leaked device_packages on {}", id);
        assert!(matches!(obj["data_source"].as_str().unwrap(), "toh" | "toh+source" | "source"));
        assert!(!obj["brand"].as_str().unwrap_or("").is_empty());
        assert!(!obj["model"].as_str().unwrap_or("").is_empty());

        let rels = obj["releases"].as_array().unwrap();
        assert!(!rels.is_empty());
        for r in rels {
            let rs = r.as_str().unwrap();
            if rs != "SNAPSHOT" {
                let (a, b) = rs.split_once('.').unwrap();
                assert!((a.parse::<u32>().unwrap(), b.parse::<u32>().unwrap()) >= min_ver);
            }
        }
        if obj.get("wifi_standards").and_then(|x| x.as_array()).map(|a| !a.is_empty()).unwrap_or(false) {
            assert!(obj.get("wifi_bands").and_then(|x| x.as_array()).map(|a| !a.is_empty()).unwrap_or(false));
        }
    }

    let rel_counts = meta["release_counts"].as_object().unwrap();
    for r in meta["active_releases"].as_array().unwrap() {
        let rs = r.as_str().unwrap();
        let expected = devs.iter().filter(|d| d["releases"].as_array().unwrap().iter().any(|x| x.as_str() == Some(rs))).count() as u64;
        assert_eq!(rel_counts[rs].as_u64().unwrap(), expected);
    }
    assert!(Regex::new(r"^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$").unwrap().is_match(meta["generated_at"].as_str().unwrap()));
}
