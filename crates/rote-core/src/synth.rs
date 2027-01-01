//! 合成事件流：给测试用，也给"首次启动就能看到效果"的演示用。
//!
//! 里面埋了三类真实世界里常见的重复动作：
//!
//! * A：Excel 复制订单号 → 切到 SAP 查询 → 回车 → 切回 Excel（跨应用、带剪贴板）
//! * B：编辑器复制链接 → 切到浏览器开新标签粘贴访问 → 关掉旧标签 → 切回编辑器
//! * C：Excel 另存 → 切到资源管理器落盘（目标窗口每次不同，会形成一个槽位）
//!
//! 中间夹随机噪声，确保挖掘器必须真的靠"重复"才能把它们挑出来。

use crate::event::{ClipKind, RawEvent};

pub struct SynthOpts {
    pub days: u32,
    pub per_day: u32,
    pub seed: u64,
    /// 第一天 0 点的时间戳（Unix 毫秒）。
    pub start_ts: u64,
}

impl Default for SynthOpts {
    fn default() -> Self {
        Self {
            days: 5,
            per_day: 9,
            seed: 0x5eed_1234,
            start_ts: 0,
        }
    }
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        if hi <= lo {
            return lo;
        }
        lo + self.next() % (hi - lo)
    }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[(self.next() % v.len() as u64) as usize]
    }
    fn hash(&mut self) -> String {
        format!("{:016x}", self.next())
    }
}

pub fn generate(o: &SynthOpts) -> Vec<RawEvent> {
    let mut rng = Rng::new(o.seed);
    let mut out: Vec<RawEvent> = Vec::new();
    let day = 86_400_000u64;

    for d in 0..o.days as u64 {
        let mut t = o.start_ts + d * day + 9 * 3_600_000 + rng.range(0, 1_800_000);
        for _ in 0..o.per_day {
            // 噪声：翻窗口、敲几个不相干的键、发一会呆
            for _ in 0..rng.range(2, 6) {
                t += rng.range(700, 6_000);
                match rng.range(0, 4) {
                    0 => {
                        let app = rng.pick(&["chrome.exe", "code.exe", "explorer.exe", "feishu.exe"]);
                        out.push(RawEvent::focus(t, app, "杂项"));
                    }
                    1 => {
                        let app = rng.pick(&["chrome.exe", "code.exe"]);
                        out.push(RawEvent::focus(t, app, "杂项"));
                        let chord = rng.pick(&["ctrl+tab", "ctrl+shift+t", "alt+left", "ctrl+l"]);
                        out.push(RawEvent::chord(t + 400, chord));
                    }
                    2 => out.push(RawEvent::idle(t, rng.range(600, 9_000) as u32)),
                    _ => out.push(RawEvent::clip(
                        t,
                        ClipKind::Text,
                        rng.hash(),
                        rng.range(3, 80) as u32,
                    )),
                }
            }
            t += rng.range(1_500, 5_000);
            t = match rng.range(0, 3) {
                0 => loop_a(&mut rng, t, &mut out),
                1 => loop_b(&mut rng, t, &mut out),
                _ => loop_c(&mut rng, t, &mut out),
            };
            t += rng.range(2_000, 9_000);
        }
    }

    out.sort_by_key(|e| e.ts);
    out
}

fn loop_a(rng: &mut Rng, t0: u64, out: &mut Vec<RawEvent>) -> u64 {
    out.push(RawEvent::focus(t0, "excel.exe", "订单#n"));
    out.push(RawEvent::chord(t0 + 1_100, "ctrl+c"));
    out.push(RawEvent::clip(
        t0 + 1_180,
        ClipKind::Text,
        rng.hash(),
        rng.range(4, 12) as u32,
    ));
    out.push(RawEvent::focus(t0 + 2_600, "sapgui.exe", "订单查询"));
    out.push(RawEvent::chord(t0 + 3_800, "ctrl+f"));
    out.push(RawEvent::chord(t0 + 4_400, "ctrl+v"));
    out.push(RawEvent::chord(t0 + 5_000, "enter"));
    out.push(RawEvent::focus(t0 + 6_900, "excel.exe", "订单#n"));
    t0 + 6_900
}

fn loop_b(rng: &mut Rng, t0: u64, out: &mut Vec<RawEvent>) -> u64 {
    out.push(RawEvent::focus(t0, "code.exe", "notes.md"));
    out.push(RawEvent::chord(t0 + 800, "ctrl+c"));
    out.push(RawEvent::clip(
        t0 + 880,
        ClipKind::Url,
        rng.hash(),
        rng.range(20, 90) as u32,
    ));
    out.push(RawEvent::focus(t0 + 2_100, "chrome.exe", "内部文档"));
    out.push(RawEvent::chord(t0 + 3_200, "ctrl+t"));
    out.push(RawEvent::chord(t0 + 3_700, "ctrl+v"));
    out.push(RawEvent::chord(t0 + 4_400, "enter"));
    out.push(RawEvent::chord(t0 + 5_600, "ctrl+w"));
    out.push(RawEvent::focus(t0 + 6_600, "code.exe", "notes.md"));
    t0 + 6_600
}

fn loop_c(rng: &mut Rng, t0: u64, out: &mut Vec<RawEvent>) -> u64 {
    let page = if rng.next() % 2 == 0 {
        "导出设置"
    } else {
        "导出预览"
    };
    out.push(RawEvent::focus(t0, "excel.exe", "报表#n"));
    out.push(RawEvent::chord(t0 + 1_000, "ctrl+shift+s"));
    out.push(RawEvent::focus(t0 + 2_200, "explorer.exe", page));
    out.push(RawEvent::chord(t0 + 3_300, "alt+d"));
    out.push(RawEvent::chord(t0 + 3_900, "enter"));
    t0 + 3_900
}

/// 演示数据：把生成器的时间轴对齐到"过去几天"。
pub fn generate_ending_now(days: u32, per_day: u32, seed: u64) -> Vec<RawEvent> {
    let now = crate::dates::now_ms();
    let start = now.saturating_sub(days as u64 * 86_400_000);
    generate(&SynthOpts {
        days,
        per_day,
        seed,
        start_ts: start,
    })
}
