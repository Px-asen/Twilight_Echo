//! Chinese Pinyin initials (`O(1)` lookup table) and locale-aware binary sort-key generation.

use std::cmp::Ordering;
use std::sync::LazyLock;

use icu_collator::options::{CollatorOptions, Strength};
use icu_collator::preferences::CollationNumericOrdering;
use icu_collator::{Collator, CollatorBorrowed, CollatorPreferences};
use icu_locale_core::locale;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

const CJK_EXT_A_START: u32 = 0x3400;
const CJK_EXT_A_END: u32 = 0x4DBF;
const CJK_EXT_A_LEN: usize = (CJK_EXT_A_END - CJK_EXT_A_START + 1) as usize; // 7,168

const CJK_MAIN_START: u32 = 0x4E00;
const CJK_MAIN_END: u32 = 0x9FFF;
const CJK_MAIN_LEN: usize = (CJK_MAIN_END - CJK_MAIN_START + 1) as usize; // 20,992

const CJK_COMPAT_START: u32 = 0xF900;
const CJK_COMPAT_END: u32 = 0xFAFF;
const CJK_COMPAT_LEN: usize = (CJK_COMPAT_END - CJK_COMPAT_START + 1) as usize; // 512

const TABLE_LEN: usize = CJK_EXT_A_LEN + CJK_MAIN_LEN + CJK_COMPAT_LEN; // 28,672 bytes

/// 23 Pinyin section boundary characters matching `src/shared/pinyinInitials.ts` (`i/u/v` omitted).
const PINYIN_BOUNDARIES: [char; 23] = [
    '阿', '芭', '擦', '搭', '蛾', '发', '噶', '哈', '机', '喀', '垃', '妈', '拿', '哦', '啪', '七',
    '然', '撒', '他', '挖', '吸', '压', '匝',
];

const PINYIN_INITIALS: [u8; 23] = [
    b'a', b'b', b'c', b'd', b'e', b'f', b'g', b'h', b'j', b'k', b'l', b'm', b'n', b'o', b'p', b'q',
    b'r', b's', b't', b'w', b'x', b'y', b'z',
];

#[inline]
fn cjk_table_index(ch: char) -> Option<usize> {
    let cp = ch as u32;
    if (CJK_EXT_A_START..=CJK_EXT_A_END).contains(&cp) {
        Some((cp - CJK_EXT_A_START) as usize)
    } else if (CJK_MAIN_START..=CJK_MAIN_END).contains(&cp) {
        Some(CJK_EXT_A_LEN + (cp - CJK_MAIN_START) as usize)
    } else if (CJK_COMPAT_START..=CJK_COMPAT_END).contains(&cp) {
        Some(CJK_EXT_A_LEN + CJK_MAIN_LEN + (cp - CJK_COMPAT_START) as usize)
    } else {
        None
    }
}

#[inline]
fn index_to_char(idx: usize) -> char {
    let cp = if idx < CJK_EXT_A_LEN {
        CJK_EXT_A_START + idx as u32
    } else if idx < CJK_EXT_A_LEN + CJK_MAIN_LEN {
        CJK_MAIN_START + (idx - CJK_EXT_A_LEN) as u32
    } else {
        CJK_COMPAT_START + (idx - CJK_EXT_A_LEN - CJK_MAIN_LEN) as u32
    };
    // SAFETY: Every value in the three CJK ranges is a valid Unicode scalar value (none in D800..=DFFF).
    char::from_u32(cp).unwrap_or('\u{FFFD}')
}

static PINYIN_COLLATOR: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    let prefs: CollatorPreferences = locale!("zh-Hans-CN-u-co-pinyin").into();
    let mut options = CollatorOptions::default();
    options.strength = Some(Strength::Primary);
    Collator::try_new(prefs, options).expect("compiled ICU zh-Hans-CN-u-co-pinyin collator")
});

static SORT_COLLATOR: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    let mut prefs: CollatorPreferences = locale!("zh-Hans-CN-u-co-pinyin").into();
    prefs.numeric_ordering = Some(CollationNumericOrdering::True);
    let mut options = CollatorOptions::default();
    options.strength = Some(Strength::Primary);
    Collator::try_new(prefs, options).expect("compiled ICU zh-Hans-CN numeric collator")
});

static PINYIN_TABLE: LazyLock<Box<[u8; TABLE_LEN]>> = LazyLock::new(|| {
    let collator = &*PINYIN_COLLATOR;
    let boundary_strs: Vec<String> = PINYIN_BOUNDARIES.iter().map(|c| c.to_string()).collect();
    let mut table = Box::new([0u8; TABLE_LEN]);
    let mut buf = [0u8; 4];

    for (idx, slot) in table.iter_mut().enumerate() {
        let ch = index_to_char(idx);
        let ch_str = ch.encode_utf8(&mut buf);
        if collator.compare(ch_str, &boundary_strs[0]) == Ordering::Less {
            *slot = b'a';
            continue;
        }
        let mut lo = 0usize;
        let mut hi = boundary_strs.len() - 1;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            match collator.compare(ch_str, &boundary_strs[mid]) {
                Ordering::Less => {
                    if mid == 0 {
                        break;
                    }
                    hi = mid - 1;
                }
                Ordering::Equal | Ordering::Greater => {
                    lo = mid + 1;
                }
            }
        }
        *slot = PINYIN_INITIALS[hi.min(PINYIN_INITIALS.len() - 1)];
    }
    table
});

/// Returns the lowercase ASCII Pinyin initial (`'a'..='z'`) for a CJK ideograph in `O(1)` time,
/// or `None` for non-CJK characters.
#[inline]
pub fn get_pinyin_initial(ch: char) -> Option<char> {
    let idx = cjk_table_index(ch)?;
    let byte = PINYIN_TABLE[idx];
    if byte == 0 { None } else { Some(byte as char) }
}

/// Computes the CJK Pinyin initials string for `input`, matching `src/shared/pinyinInitials.ts`:
/// only CJK BMP ideographs (`U+3400..=U+4DBF`, `U+4E00..=U+9FFF`, `U+F900..=U+FAFF`) map to
/// their lowercase ASCII Pinyin initial; all non-CJK characters (ASCII letters, digits, spaces,
/// emoji, Ext-B+) are skipped.
pub fn get_pinyin_initials(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if let Some(initial) = get_pinyin_initial(ch) {
            out.push(initial);
        }
    }
    out
}

/// Computes the browse index bucket (`'A'..='Z'` or `'#'`), matching `collectionIndexLetter` in
/// `src/shared/libraryCollections.ts`.
pub fn collection_index_letter(name: &str) -> char {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return '#';
    }
    let first = trimmed
        .nfkd()
        .find(|ch| !is_combining_mark(*ch) && !ch.is_whitespace());
    let Some(first_char) = first else {
        return '#';
    };
    let upper = first_char.to_ascii_uppercase();
    if upper.is_ascii_uppercase() {
        upper
    } else if let Some(pinyin) = get_pinyin_initial(first_char) {
        pinyin.to_ascii_uppercase()
    } else {
        '#'
    }
}

/// Generates a deterministic binary collation sort key under `zh-Hans-CN-u-co-pinyin` with
/// numeric ordering (`Track 2` < `Track 10`) and primary strength (`sensitivity: 'base'`), plus
/// a case-folded UTF-8 tiebreaker separated by `\0` so identical primary keys still sort cleanly.
pub fn build_zh_sort_key(text: &str) -> Vec<u8> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut key = Vec::with_capacity(trimmed.len() * 2 + 4);
    let _ = SORT_COLLATOR.write_sort_key_to(trimmed, &mut key);
    key.push(0);
    for ch in trimmed.nfkc().flat_map(char::to_lowercase) {
        let mut buf = [0u8; 4];
        key.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
    }
    key
}

/// Compares two strings directly with the same `zh-Hans-CN` numeric collator used for BLOB keys.
pub fn compare_zh_numeric(left: &str, right: &str) -> Ordering {
    SORT_COLLATOR.compare(left.trim(), right.trim())
}

/// The Electron database uses non-numeric pinyin ordering to break equal
/// counts and dates. Explicit label sorts use the numeric collator above.
pub fn compare_zh_lexical(left: &str, right: &str) -> Ordering {
    PINYIN_COLLATOR.compare(left.trim(), right.trim()).then_with(|| left.cmp(right))
}
