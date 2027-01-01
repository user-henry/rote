//! 小工具：中位数、分位数、集合相似度、稳定哈希。

use std::collections::HashSet;

/// 中位数（会排序输入副本）。
pub fn median_u64(mut v: Vec<u64>) -> u64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    let m = v.len() / 2;
    if v.len() % 2 == 0 {
        (v[m - 1] + v[m]) / 2
    } else {
        v[m]
    }
}

/// 第 90 百分位（会排序输入副本）。
pub fn p90_u64(mut v: Vec<u64>) -> u64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    let idx = ((v.len() - 1) * 9) / 10;
    v[idx]
}

/// 两个"出现位置集合"的 Jaccard 相似度，用来压掉高度重叠的近重复模式。
pub fn jaccard(a: &[usize], b: &[usize]) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 0.0;
    }
    let sa: HashSet<usize> = a.iter().copied().collect();
    let sb: HashSet<usize> = b.iter().copied().collect();
    let inter = sa.intersection(&sb).count() as f64;
    let union = sa.union(&sb).count() as f64;
    if union == 0.0 {
        0.0
    } else {
        inter / union
    }
}

/// FNV-1a，64 位。用于给剪贴板载荷和配方做稳定指纹。
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub fn hex16(v: u64) -> String {
    format!("{v:016x}")
}

/// 由若干字段拼出一个稳定的短指纹。
pub fn sig(parts: &[&str]) -> String {
    let joined = parts.join("\u{1}");
    hex16(fnv1a(joined.as_bytes()))[..12].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_handles_odd_and_even() {
        assert_eq!(median_u64(vec![3, 1, 2]), 2);
        assert_eq!(median_u64(vec![4, 1, 3, 2]), 2);
        assert_eq!(median_u64(vec![]), 0);
    }

    #[test]
    fn p90_picks_upper_tail() {
        assert_eq!(p90_u64(vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]), 9);
    }

    #[test]
    fn jaccard_is_symmetric() {
        let a = vec![1, 2, 3];
        let b = vec![3, 4];
        assert!((jaccard(&a, &b) - 0.25).abs() < 1e-9);
    }

    #[test]
    fn hash_is_stable() {
        assert_eq!(fnv1a(b"rote"), fnv1a(b"rote"));
        assert_ne!(fnv1a(b"rote"), fnv1a(b"rote "));
    }
}
