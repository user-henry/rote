//! 本地存储：全部是明文 JSON / JSONL，放在用户自己的目录里。
//! 没有数据库、没有网络、没有遥测——用户随时可以打开文件夹看，也可以一键删光。

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::event::RawEvent;
use crate::ledger::Ledger;
use crate::recipe::Recipe;
use crate::settings::Settings;

/// 采集阶段记下来的剪贴板文本。只在用户允许时才会产生。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClipText {
    pub ts: u64,
    pub hash: String,
    pub text: String,
}

pub struct Store {
    pub root: PathBuf,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn events_dir(&self) -> PathBuf {
        self.root.join("events")
    }

    pub fn ensure(&self) -> io::Result<()> {
        fs::create_dir_all(self.events_dir())
    }

    fn events_path(&self, date: &str) -> PathBuf {
        self.events_dir().join(format!("{date}.jsonl"))
    }

    /// 追加写当天的形状事件。一行一个 JSON，方便用户自己 grep。
    pub fn append_events(&self, date: &str, events: &[RawEvent]) -> io::Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        self.ensure()?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.events_path(date))?;
        let mut buf = String::with_capacity(events.len() * 64);
        for e in events {
            buf.push_str(&serde_json::to_string(e).unwrap_or_default());
            buf.push('\n');
        }
        f.write_all(buf.as_bytes())
    }

    pub fn load_events(&self, date: &str) -> Vec<RawEvent> {
        let path = self.events_path(date);
        let Ok(text) = fs::read_to_string(path) else {
            return Vec::new();
        };
        text.lines()
            .filter_map(|l| serde_json::from_str::<RawEvent>(l).ok())
            .collect()
    }

    /// 按日期排序的最近 N 天（文件名是 YYYY-MM-DD，天然有序）。
    pub fn recent_dates(&self, days: usize) -> Vec<String> {
        let Ok(rd) = fs::read_dir(self.events_dir()) else {
            return Vec::new();
        };
        let mut dates: Vec<String> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                name.strip_suffix(".jsonl").map(|s| s.to_string())
            })
            .collect();
        dates.sort();
        if dates.len() > days {
            dates.split_off(dates.len() - days)
        } else {
            dates
        }
    }

    /// 载入最近 N 天的全部事件（旧 → 新）。
    pub fn load_recent(&self, days: usize) -> Vec<RawEvent> {
        let mut all = Vec::new();
        for d in self.recent_dates(days) {
            all.extend(self.load_events(&d));
        }
        all.sort_by_key(|e| e.ts);
        all
    }

    fn read_json<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        let path = self.root.join(name);
        let Ok(text) = fs::read_to_string(path) else {
            return T::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    fn write_json<T: Serialize>(&self, name: &str, v: &T) -> io::Result<()> {
        self.ensure()?;
        let path = self.root.join(name);
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(v).unwrap_or_default())?;
        fs::rename(tmp, path)
    }

    pub fn load_recipes(&self) -> Vec<Recipe> {
        self.read_json("recipes.json")
    }

    pub fn save_recipes(&self, v: &[Recipe]) -> io::Result<()> {
        self.write_json("recipes.json", &v)
    }

    pub fn load_ledger(&self) -> Ledger {
        self.read_json("ledger.json")
    }

    pub fn save_ledger(&self, v: &Ledger) -> io::Result<()> {
        self.write_json("ledger.json", v)
    }

    pub fn load_settings(&self) -> Settings {
        self.read_json("settings.json")
    }

    pub fn save_settings(&self, v: &Settings) -> io::Result<()> {
        self.write_json("settings.json", v)
    }

    // ---------------------------------------------------------------- 剪贴板内容

    fn clip_path(&self) -> PathBuf {
        self.root.join("clipboard.jsonl")
    }

    /// 记录剪贴板文本（供回放时模拟粘贴）。单独一个文件：
    /// 事件流仍然是内容无关的，用户想清掉内容随时可以只删这一个文件。
    pub fn append_clip_texts(&self, entries: &[ClipText]) -> io::Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        self.ensure()?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.clip_path())?;
        let mut buf = String::with_capacity(entries.len() * 128);
        for e in entries {
            buf.push_str(&serde_json::to_string(e).unwrap_or_default());
            buf.push('\n');
        }
        f.write_all(buf.as_bytes())
    }

    /// hash → 文本。同一个 hash 后写的覆盖先写的。
    pub fn load_clip_texts(&self) -> HashMap<String, String> {
        let Ok(text) = fs::read_to_string(self.clip_path()) else {
            return HashMap::new();
        };
        let mut map: HashMap<String, String> = HashMap::new();
        for line in text.lines() {
            if let Ok(entry) = serde_json::from_str::<ClipText>(line) {
                map.insert(entry.hash, entry.text);
            }
        }
        map
    }

    /// 只保留最近 keep 条。内容会被定期清理，不会无限堆积。
    pub fn purge_clip_texts(&self, keep: usize) -> io::Result<usize> {
        let path = self.clip_path();
        let Ok(text) = fs::read_to_string(&path) else {
            return Ok(0);
        };
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        if lines.len() <= keep {
            return Ok(0);
        }
        let removed = lines.len() - keep;
        let kept = lines[removed..].join("\n") + "\n";
        fs::write(&path, kept)?;
        Ok(removed)
    }

    /// 只保留最近 keep_days 个事件文件。
    pub fn purge(&self, keep_days: usize) -> io::Result<usize> {
        let dates = self.recent_dates(usize::MAX);
        if dates.len() <= keep_days {
            return Ok(0);
        }
        let mut removed = 0;
        for d in &dates[..dates.len() - keep_days] {
            if fs::remove_file(self.events_path(d)).is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// 一键删光：事件 + 配方 + 台账 + 剪贴板内容。
    pub fn wipe(&self) -> io::Result<()> {
        let _ = fs::remove_dir_all(self.events_dir());
        for f in ["recipes.json", "ledger.json", "clipboard.jsonl"] {
            let _ = fs::remove_file(self.root.join(f));
        }
        self.ensure()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::ClipKind;

    fn tmp_root(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("rote-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn appends_and_reads_events() {
        let store = Store::new(tmp_root("events"));
        let evs = vec![
            RawEvent::focus(1, "excel.exe", "订单#n"),
            RawEvent::clip(2, ClipKind::Text, "abcd", 4),
        ];
        store.append_events("2027-01-01", &evs).unwrap();
        store.append_events("2027-01-01", &evs).unwrap();
        assert_eq!(store.load_events("2027-01-01").len(), 4);
        assert_eq!(store.recent_dates(10), vec!["2027-01-01".to_string()]);
    }

    #[test]
    fn round_trips_settings_and_purges() {
        let store = Store::new(tmp_root("purge"));
        for d in ["2027-01-01", "2027-01-02", "2027-01-03"] {
            store
                .append_events(d, &[RawEvent::focus(0, "excel.exe", "a")])
                .unwrap();
        }
        assert_eq!(store.purge(2).unwrap(), 1);
        assert_eq!(store.recent_dates(9), vec!["2027-01-02", "2027-01-03"]);

        let mut s = Settings::default();
        s.paused = true;
        store.save_settings(&s).unwrap();
        assert!(store.load_settings().paused);
    }
}
