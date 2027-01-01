//! 把"人看到的东西"压成"算法能泛化的东西"。
//!
//! 这一步是整个产品能不能挖出东西的分水岭：真实工作里同一个窗口的标题每天都不同
//! （`订单 #10234`、`订单 #8821`……）。如果不做归一化，序列挖掘会把 12 次相同操作
//! 看成 12 条互不相关的序列，永远挖不出模式。

/// 标题归一化：`订单 #10234 - Excel` → `订单#n`
///
/// 规则：
/// 1. 多个标题段（`A - B`）只取第一段；
/// 2. 小写、压缩空白；
/// 3. 连续的 ASCII 数字串 → `#n`，长十六进制串（≥8）→ `#id`；
/// 4. 截断到 48 字符。
pub fn normalize_title(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let mut head = trimmed;
    for sep in [" - ", " — ", " – ", " | ", " · ", " : "] {
        if let Some(idx) = trimmed.find(sep) {
            let candidate = &trimmed[..idx];
            if candidate.chars().count() >= 2 {
                head = candidate;
            }
            break;
        }
    }

    let lowered = head.to_lowercase();
    let collapsed = collapse_ws(&lowered);
    let masked = mask_variables(&collapsed);
    masked.chars().take(48).collect()
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    out.trim_end().to_string()
}

/// 只把 ASCII 字母数字当作"变量载体"：中日韩字符本身是稳定的，不该被吃掉。
fn mask_variables(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.is_empty() {
            return;
        }
        if run.chars().all(|c| c.is_ascii_digit()) {
            // 已经是 `#n` 形态就不要再套一层（保证幂等）
            if out.ends_with('#') {
                out.push('n');
            } else {
                out.push_str("#n");
            }
        } else if run.len() >= 8 && run.chars().all(|c| c.is_ascii_hexdigit()) {
            out.push_str("#id");
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            // `订单 #10234` 与 `订单#10234` 应该归一化成同一个类
            if c == '#' && out.ends_with(' ') {
                out.pop();
            }
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

/// 进程名 → 人看的应用名。
pub fn app_display(app: &str) -> String {
    let key = app.trim().to_lowercase();
    let key = key.trim_end_matches(".exe");
    let mapped = match key {
        "excel" => "Excel",
        "winword" => "Word",
        "powerpnt" => "PowerPoint",
        "et" => "WPS 表格",
        "wpp" => "WPS 演示",
        "wps" => "WPS",
        "chrome" => "Chrome",
        "msedge" => "Edge",
        "firefox" => "Firefox",
        "code" => "VS Code",
        "explorer" => "资源管理器",
        "notepad" => "记事本",
        "notepad++" => "Notepad++",
        "sapgui" | "saplogon" => "SAP",
        "wechat" | "weixin" => "微信",
        "feishu" | "lark" => "飞书",
        "dingtalk" => "钉钉",
        "outlook" => "Outlook",
        "photoshop" => "Photoshop",
        "illustrator" => "Illustrator",
        "idea64" | "idea" => "IntelliJ",
        "pycharm64" | "pycharm" => "PyCharm",
        "windowsterminal" => "Terminal",
        "cmd" => "命令提示符",
        "powershell" | "pwsh" => "PowerShell",
        "acrobat" | "acrord32" => "Acrobat",
        "foxitreader" => "福昕阅读器",
        "teams" => "Teams",
        "slack" => "Slack",
        "notion" => "Notion",
        "telegram" => "Telegram",
        "qq" => "QQ",
        _ => "",
    };
    if !mapped.is_empty() {
        return mapped.to_string();
    }
    if key.is_empty() {
        return app.to_string();
    }
    let mut chars = key.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => app.to_string(),
    }
}

/// `ctrl+shift+s` → `Ctrl + Shift + S`
pub fn chord_display(seq: &str) -> String {
    seq.split('+')
        .map(|part| match part.trim() {
            "ctrl" => "Ctrl".to_string(),
            "shift" => "Shift".to_string(),
            "alt" => "Alt".to_string(),
            "win" => "Win".to_string(),
            other => {
                let mut chars = other.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            }
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_numbers_so_titles_collapse() {
        assert_eq!(normalize_title("订单 #10234 - Excel"), "订单#n");
        assert_eq!(normalize_title("订单 #8821 - Excel"), "订单#n");
    }

    #[test]
    fn keeps_stable_chinese_text() {
        assert_eq!(normalize_title("发票明细"), "发票明细");
    }

    #[test]
    fn masks_long_hex_ids() {
        assert_eq!(normalize_title("token a1b2c3d4e5"), "token #id");
    }

    #[test]
    fn drops_trailing_app_segment() {
        assert_eq!(normalize_title("报表 | Chrome"), "报表");
    }

    #[test]
    fn collapses_whitespace_and_case() {
        assert_eq!(normalize_title("  Hello   World  "), "hello world");
    }

    #[test]
    fn display_names() {
        assert_eq!(app_display("EXCEL.EXE"), "Excel");
        assert_eq!(app_display("code.exe"), "VS Code");
        assert_eq!(chord_display("ctrl+shift+s"), "Ctrl + Shift + S");
    }
}
