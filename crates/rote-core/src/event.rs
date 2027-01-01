//! 采集层的输出格式：只描述"形状"，不描述"内容"。

use serde::{Deserialize, Serialize};

/// 剪贴板载荷的类型。注意：哈希与长度是元数据，内容在采集层算完哈希即丢弃。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipKind {
    Text,
    Number,
    Url,
    Files,
    Image,
    Other,
}

impl ClipKind {
    pub fn label(self) -> &'static str {
        match self {
            ClipKind::Text => "文本",
            ClipKind::Number => "数字",
            ClipKind::Url => "网址",
            ClipKind::Files => "文件",
            ClipKind::Image => "图片",
            ClipKind::Other => "其他",
        }
    }
}

/// 一条原始事件。`ts` 是 Unix 毫秒。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RawEvent {
    pub ts: u64,
    pub kind: EvKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k")]
pub enum EvKind {
    /// 前台窗口切换。`class` 是归一化后的标题类（见 [`crate::text::normalize_title`]）。
    Focus { app: String, class: String },
    /// 一个快捷键和弦（只在按住修饰键时记录，纯打字永远不会被记录）。
    Chord { seq: String },
    /// 剪贴板发生变化。`hash` 是载荷的 FNV-1a 十六进制串，仅用于同一次操作内的相等性判断。
    Clip {
        kind: ClipKind,
        hash: String,
        len: u32,
    },
    /// 空闲间隙。
    Idle { ms: u32 },
}

impl RawEvent {
    pub fn focus(ts: u64, app: impl Into<String>, class: impl Into<String>) -> Self {
        Self {
            ts,
            kind: EvKind::Focus {
                app: app.into(),
                class: class.into(),
            },
        }
    }

    pub fn chord(ts: u64, seq: impl Into<String>) -> Self {
        Self {
            ts,
            kind: EvKind::Chord { seq: seq.into() },
        }
    }

    pub fn clip(ts: u64, kind: ClipKind, hash: impl Into<String>, len: u32) -> Self {
        Self {
            ts,
            kind: EvKind::Clip {
                kind,
                hash: hash.into(),
                len,
            },
        }
    }

    pub fn idle(ts: u64, ms: u32) -> Self {
        Self {
            ts,
            kind: EvKind::Idle { ms },
        }
    }

    /// 事件所属的应用；用于按应用白名单过滤。
    pub fn app(&self) -> Option<&str> {
        match &self.kind {
            EvKind::Focus { app, .. } => Some(app),
            _ => None,
        }
    }
}
