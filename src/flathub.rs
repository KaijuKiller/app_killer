// SPDX-License-Identifier: MIT OR Apache-2.0
//! Minimal Flathub API client (uses the system `curl`, so proxies and system
//! CA certificates just work). Parsing is deliberately tolerant of schema drift.
use crate::icons::load_pixels_from_bytes;
use crate::model::{AppEntry, Kind, Pixels};
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub const API: &str = "https://flathub.org/api/v2";
pub const REPO: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";

pub const CATEGORIES: [(&str, &str); 11] = [
    ("All", ""),
    ("Audio & Video", "AudioVideo"),
    ("Development", "Development"),
    ("Education", "Education"),
    ("Games", "Game"),
    ("Graphics", "Graphics"),
    ("Networking", "Network"),
    ("Office", "Office"),
    ("Science", "Science"),
    ("System", "System"),
    ("Utilities", "Utility"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Downloads,
    Age,
    Rating,
}

impl Sort {
    pub const ALL: [Sort; 3] = [Sort::Downloads, Sort::Age, Sort::Rating];
    pub fn label(self) -> &'static str {
        match self {
            Sort::Downloads => "Downloads",
            Sort::Age => "Age",
            Sort::Rating => "Rating",
        }
    }
}

pub fn fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
    curl(&[url])
}

/// Run curl with common options plus `extra` (the URL goes last).
fn curl(extra: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new("curl")
        .args(["-sSfL", "--max-time", "25", "-A", "app_killer/0.3"])
        .args(extra)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn fetch_json(url: &str) -> Result<Value, String> {
    let b = fetch_bytes(url)?;
    serde_json::from_slice(&b).map_err(|e| format!("bad JSON from {url}: {e}"))
}

fn s(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|k| v.get(*k).and_then(|x| x.as_str()))
        .unwrap_or("")
        .to_string()
}

fn num(v: &Value, keys: &[&str]) -> f64 {
    keys.iter()
        .find_map(|k| {
            let x = v.get(*k)?;
            x.as_f64().or_else(|| {
                x.as_str()
                    .and_then(|s| s.parse().ok().or_else(|| parse_date(s)))
            })
        })
        .unwrap_or(0.0)
}

/// "YYYY-MM-DD..." -> unix seconds (approx, UTC).
fn parse_date(s: &str) -> Option<f64> {
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let m: i64 = s.get(5..7)?.parse().ok()?;
    let d: i64 = s.get(8..10)?.parse().ok()?;
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(((era * 146097 + doe - 719468) * 86400) as f64)
}

fn parse_hits(v: &Value) -> Vec<AppEntry> {
    let arr = v.get("hits").or_else(|| v.get("apps")).unwrap_or(v);
    let Some(arr) = arr.as_array() else {
        return vec![];
    };
    arr.iter()
        .filter_map(|h| {
            if let Some(id) = h.as_str() {
                let mut e = AppEntry::new(id.rsplit('.').next().unwrap_or(id), Kind::Flathub);
                e.id = id.to_string();
                return Some(e);
            }
            let id = s(h, &["app_id", "flatpakAppId", "id"]);
            if id.is_empty() {
                return None;
            }
            let mut e = AppEntry::new(s(h, &["name"]), Kind::Flathub);
            if e.name.is_empty() {
                e.name = id.clone();
            }
            e.id = id;
            e.summary = s(h, &["summary"]);
            e.hub.downloads = num(h, &["installs_last_month", "downloads", "installs"]) as u64;
            e.hub.added = num(h, &["added_at", "release_date", "created_at", "updated_at"]) as i64;
            e.hub.rating = num(
                h,
                &[
                    "rating",
                    "favorites_count",
                    "star_count",
                    "stars",
                    "trending",
                ],
            );
            let icon = s(h, &["icon", "iconDesktopUrl", "iconMobileUrl"]);
            e.hub.icon_url = (!icon.is_empty()).then_some(icon);
            Some(e)
        })
        .collect()
}

pub fn fetch_list(category: &str) -> Result<Vec<AppEntry>, String> {
    let urls: Vec<String> = if category.is_empty() {
        vec![
            format!("{API}/collection/popular?page=1&per_page=120"),
            format!("{API}/popular/last-month"),
        ]
    } else {
        vec![
            format!("{API}/collection/category/{category}?page=1&per_page=120"),
            format!("{API}/category/{category}?page=1&per_page=120"),
        ]
    };
    let mut last_err = String::from("no response");
    for u in urls {
        match fetch_json(&u) {
            Ok(v) => {
                let hits = parse_hits(&v);
                if !hits.is_empty() {
                    return Ok(hits);
                }
                last_err = "Flathub returned no applications".into();
            }
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Search all of Flathub. An empty result is a valid "no matches".
pub fn search(query: &str) -> Result<Vec<AppEntry>, String> {
    let body = serde_json::json!({ "query": query, "filters": [] }).to_string();
    let last_err: String = match curl(&[
        "-H",
        "Content-Type: application/json",
        "-H",
        "Accept: application/json",
        "--data-binary",
        &body,
        &format!("{API}/search"),
    ]) {
        Ok(b) => match serde_json::from_slice::<Value>(&b) {
            Ok(v) if v.get("hits").is_some() => return Ok(parse_hits(&v)),
            Ok(_) => "unexpected search response".into(),
            Err(e) => format!("bad JSON from search: {e}"),
        },
        Err(e) => e,
    };
    // Older API, kept as a fallback.
    match fetch_json(&format!(
        "https://flathub.org/api/v1/apps/search/{}",
        percent_encode(query)
    )) {
        Ok(v) if v.is_array() => Ok(parse_hits(&v)),
        Ok(_) => Err(last_err),
        Err(e) => Err(if last_err.is_empty() { e } else { last_err }),
    }
}

#[derive(Clone, Debug, Default)]
pub struct HubDetail {
    pub summary: String,
    pub description: String,
    pub developer: String,
    pub license: String,
    pub homepage: String,
    pub version: String,
    pub screenshots: Vec<String>,
}

pub fn fetch_detail(app_id: &str) -> Result<HubDetail, String> {
    let v = fetch_json(&format!("{API}/appstream/{app_id}"))?;
    let mut d = HubDetail {
        summary: s(&v, &["summary"]),
        description: crate::system::markup_to_text(&s(&v, &["description"])),
        developer: s(&v, &["developer_name"]),
        license: s(&v, &["project_license"]),
        ..Default::default()
    };
    if let Some(u) = v.get("urls") {
        d.homepage = s(u, &["homepage"]);
    }
    if let Some(r) = v
        .get("releases")
        .and_then(|r| r.as_array())
        .and_then(|a| a.first())
    {
        d.version = s(r, &["version"]);
    }
    if let Some(shots) = v.get("screenshots").and_then(|x| x.as_array()) {
        for sh in shots {
            if let Some(sizes) = sh.get("sizes").and_then(|x| x.as_object()) {
                // choose the size whose width is closest to 1000px
                let best = sizes
                    .iter()
                    .filter_map(|(k, u)| {
                        let w: i64 = k.split('x').next()?.parse().ok()?;
                        Some(((w - 1000).abs(), u.as_str()?.to_string()))
                    })
                    .min_by_key(|(d, _)| *d);
                if let Some((_, u)) = best {
                    d.screenshots.push(u);
                    continue;
                }
            }
            let u = s(sh, &["imgDesktopUrl", "imgMobileUrl", "thumbUrl", "url"]);
            if !u.is_empty() {
                d.screenshots.push(u);
            }
        }
    }
    if d.description.is_empty() && d.summary.is_empty() {
        return Err("no description in Flathub response".into());
    }
    Ok(d)
}

pub fn cache_dir() -> PathBuf {
    let d = dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("app_killer");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn download_cached(url: &str) -> Option<PathBuf> {
    let name: String = url
        .rsplit('/')
        .next()?
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || ".-_".contains(*c))
        .collect();
    let h = url.bytes().fold(1469598103934665603u64, |h, b| {
        (h ^ b as u64).wrapping_mul(1099511628211)
    });
    let p = cache_dir().join(format!("{h:x}-{name}"));
    if p.exists() {
        return Some(p);
    }
    let bytes = fetch_bytes(url).ok()?;
    std::fs::write(&p, bytes).ok()?;
    Some(p)
}

pub fn fetch_icon(url: &str, w: u32, h: u32) -> Option<Pixels> {
    let p = download_cached(url)?;
    let bytes = std::fs::read(p).ok()?;
    load_pixels_from_bytes(&bytes, w, h)
}

/// An app's icon both as pixel art and as the full image (for sharp icons).
pub fn fetch_big_icon(url: &str, w: u32, h: u32) -> Option<(Pixels, image::RgbaImage)> {
    let p = download_cached(url)?;
    let bytes = std::fs::read(p).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    Some((load_pixels_from_bytes(&bytes, w, h)?, img))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_encoding() {
        assert_eq!(parse_date("1970-01-02T00:00:00Z"), Some(86400.0));
        assert_eq!(percent_encode("a b/ü"), "a%20b%2F%C3%BC");
    }

    #[test]
    fn hits_are_tolerant() {
        let v: Value = serde_json::from_str(
            r#"{"hits":[{"app_id":"org.a.A","name":"A","installs_last_month":5,"added_at":"2020-01-01"},{"name":"no id"}]}"#,
        )
        .unwrap();
        let h = parse_hits(&v);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].id, "org.a.A");
        assert_eq!(h[0].hub.downloads, 5);
        assert!(h[0].hub.added > 0);
        // legacy v1 shape
        let v: Value = serde_json::from_str(r#"[{"flatpakAppId":"org.b.B","name":"B"}]"#).unwrap();
        assert_eq!(parse_hits(&v)[0].id, "org.b.B");
    }
}
