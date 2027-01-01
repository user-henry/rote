//! 用户设置。默认值站在"隐私优先"一侧。

use serde::{Deserialize, Serialize};

fn default_retention() -> u32 {
    14
}
fn default_min_support() -> usize {
    3
}
fn default_min_gain() -> f64 {
    20.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 暂停采集（钩子仍在，但事件被丢弃）。
    pub paused: bool,
    /// 是否采集剪贴板变化（只记类型/长度/哈希，内容永不落盘）。
    pub capture_clipboard: bool,
    /// 是否把剪贴板**文本**也存到本地，用于回放时"模拟粘贴"。
    /// 关掉之后所有粘贴都退回实时剪贴板。
    pub record_clipboard_text: bool,
    /// 开机自启（写 HKCU\...\Run，用户可随时关掉）。
    pub autostart: bool,
    /// 非空时表示"只采集这些应用"。
    pub whitelist: Vec<String>,
    /// 永不采集的应用。
    pub blacklist: Vec<String>,
    pub retention_days: u32,
    /// 一条模式至少重复多少次才推荐。
    pub min_support: usize,
    /// 每周可省秒数低于此值不推荐。
    pub min_weekly_gain_s: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            paused: false,
            capture_clipboard: true,
            record_clipboard_text: true,
            autostart: false,
            whitelist: Vec::new(),
            blacklist: vec![
                "keepass.exe".into(),
                "1password.exe".into(),
                "bitwarden.exe".into(),
                "lastpass.exe".into(),
            ],
            retention_days: default_retention(),
            min_support: default_min_support(),
            min_weekly_gain_s: default_min_gain(),
        }
    }
}

impl Settings {
    /// 这个应用的事件要不要落盘。
    pub fn allows(&self, app: &str) -> bool {
        let a = app.trim().to_lowercase();
        if a.is_empty() {
            return false;
        }
        if self.blacklist.iter().any(|b| b.to_lowercase() == a) {
            return false;
        }
        if self.whitelist.is_empty() {
            return true;
        }
        self.whitelist.iter().any(|w| w.to_lowercase() == a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blacklist_wins() {
        let s = Settings::default();
        assert!(!s.allows("KeePass.exe"));
        assert!(s.allows("excel.exe"));
    }

    #[test]
    fn whitelist_restricts_when_present() {
        let mut s = Settings::default();
        s.whitelist = vec!["excel.exe".into()];
        assert!(s.allows("excel.exe"));
        assert!(!s.allows("chrome.exe"));
    }
}
