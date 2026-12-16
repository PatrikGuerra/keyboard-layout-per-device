//! `layouts.ini`: one `device path = KLID` pair per line. Pure code, no Windows calls.

use std::collections::BTreeMap;

const HEADER: &str = "# keyboard device path = layout KLID (8 hex digits)\n\
# 00010416 = Portuguese (Brazil ABNT2), 00000409 = US\n";

#[derive(Default)]
pub struct Config {
    map: BTreeMap<String, String>,
}

/// Returns the KLID in upper case if it has exactly 8 hex digits.
pub fn normalize_klid(s: &str) -> Option<String> {
    let t = s.trim();
    (t.len() == 8 && t.chars().all(|c| c.is_ascii_hexdigit())).then(|| t.to_ascii_uppercase())
}

/// KLID for a layout whose HKL has the same language in both halves (e.g. US = 0x04090409).
/// Layouts with a special layout id (e.g. ABNT2) return None: the caller must ask Windows.
pub fn klid_from_simple_hkl(hkl: u32) -> Option<String> {
    let (hi, lo) = ((hkl >> 16) as u16, hkl as u16);
    (hi == lo).then(|| format!("0000{lo:04X}"))
}

impl Config {
    /// Lines that are empty, start with `#`, `;` or `[`, or are malformed are ignored.
    pub fn parse(text: &str) -> Self {
        let mut map = BTreeMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with(['#', ';', '[']) {
                continue;
            }
            if let Some((dev, klid)) = line.rsplit_once('=') {
                if let Some(klid) = normalize_klid(klid) {
                    map.insert(dev.trim().to_lowercase(), klid);
                }
            }
        }
        Config { map }
    }

    pub fn get(&self, device: &str) -> Option<&str> {
        self.map.get(&device.to_lowercase()).map(String::as_str)
    }

    /// Returns false (and changes nothing) if `klid` is not a valid KLID.
    pub fn set(&mut self, device: &str, klid: &str) -> bool {
        match normalize_klid(klid) {
            Some(k) => {
                self.map.insert(device.trim().to_lowercase(), k);
                true
            }
            None => false,
        }
    }

    pub fn render(&self) -> String {
        let mut out = String::from(HEADER);
        for (dev, klid) in &self.map {
            out.push_str(&format!("{dev} = {klid}\n"));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEV: &str =
        r"\\?\HID#VID_046D&PID_C31C#7&2a3f&0&0000#{884b96c3-56ef-11d1-bc8c-00a0c91405dd}";

    #[test]
    fn parses_pairs_and_ignores_noise() {
        let text = format!("# c\n; c\n[keyboards]\n\n{DEV} = 00010416\nbad line\nx = 123\n");
        let cfg = Config::parse(&text);
        assert_eq!(cfg.get(DEV), Some("00010416"));
        assert_eq!(cfg.map.len(), 1);
    }

    #[test]
    fn lookup_ignores_case_and_klid_is_upper() {
        let mut cfg = Config::default();
        assert!(cfg.set(DEV, "0000040a"));
        assert_eq!(cfg.get(&DEV.to_uppercase()), Some("0000040A"));
    }

    #[test]
    fn rdp_keys_work_like_device_keys() {
        let cfg = Config::parse("rdp:Laptop-A = 00000409\nrdp:* = 00010416\n");
        assert_eq!(cfg.get("rdp:laptop-a"), Some("00000409"));
        assert_eq!(cfg.get("rdp:*"), Some("00010416"));
        assert_eq!(cfg.get("rdp:other"), None);
    }

    #[test]
    fn rejects_bad_klid() {
        let mut cfg = Config::default();
        assert!(!cfg.set(DEV, "ABNT2"));
        assert!(!cfg.set(DEV, "0001041"));
        assert!(cfg.get(DEV).is_none());
    }

    #[test]
    fn simple_hkl_to_klid() {
        assert_eq!(
            klid_from_simple_hkl(0x0409_0409).as_deref(),
            Some("00000409")
        );
        assert_eq!(klid_from_simple_hkl(0xF013_0416), None);
    }

    #[test]
    fn render_round_trips() {
        let mut cfg = Config::default();
        cfg.set(DEV, "00010416");
        let again = Config::parse(&cfg.render());
        assert_eq!(again.get(DEV), Some("00010416"));
    }
}
