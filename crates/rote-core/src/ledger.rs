//! 台账：只记"真的省下来的时间"。
//!
//! 大多数效率软件报的是"你用了多久某应用"，那是别人的 KPI。
//! 这里记的是：一次重复动作本来要 5.2 秒，一键执行用了 0.9 秒，省下 4.3 秒，而已。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct DayStat {
    pub saved_s: f64,
    pub runs: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Ledger {
    /// key 是 `YYYY-MM-DD`；BTreeMap 让"最近 N 天"可以按日期序取。
    pub days: BTreeMap<String, DayStat>,
}

impl Ledger {
    pub fn record(&mut self, date: &str, saved_s: f64) -> DayStat {
        let d = self.days.entry(date.to_string()).or_default();
        d.saved_s += saved_s.max(0.0);
        d.runs += 1;
        *d
    }

    pub fn day(&self, date: &str) -> DayStat {
        self.days.get(date).copied().unwrap_or_default()
    }

    /// 最近 7 个有记录的日子的合计。
    pub fn last_week(&self) -> f64 {
        self.days.values().rev().take(7).map(|d| d.saved_s).sum()
    }

    pub fn total(&self) -> f64 {
        self.days.values().map(|d| d.saved_s).sum()
    }

    /// 最近 N 天的每日秒数（旧 → 新），给 UI 画一个小柱状图。
    pub fn recent(&self, n: usize) -> Vec<(String, f64)> {
        let mut v: Vec<(String, f64)> = self
            .days
            .iter()
            .rev()
            .take(n)
            .map(|(k, d)| (k.clone(), d.saved_s))
            .collect();
        v.reverse();
        v
    }
}

pub fn humanize_seconds(s: f64) -> String {
    if s < 60.0 {
        format!("{:.0} 秒", s)
    } else if s < 3600.0 {
        format!("{:.1} 分钟", s / 60.0)
    } else {
        format!("{:.1} 小时", s / 3600.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accumulates_per_day() {
        let mut l = Ledger::default();
        l.record("2027-01-01", 4.3);
        l.record("2027-01-01", 5.0);
        assert!((l.day("2027-01-01").saved_s - 9.3).abs() < 1e-9);
        assert_eq!(l.day("2027-01-01").runs, 2);
        assert_eq!(l.day("2027-01-02").runs, 0);
    }

    #[test]
    fn last_week_only_counts_seven_days() {
        let mut l = Ledger::default();
        for i in 1..=10 {
            l.record(&format!("2027-01-{i:02}"), 10.0);
        }
        assert!((l.last_week() - 70.0).abs() < 1e-9);
        assert!((l.total() - 100.0).abs() < 1e-9);
    }

    #[test]
    fn humanizes() {
        assert_eq!(humanize_seconds(45.0), "45 秒");
        assert_eq!(humanize_seconds(90.0), "1.5 分钟");
    }
}
