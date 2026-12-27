//! Zero-dependency `no_std` JSON parser and Palico equipment manifest model.

use alloc::{
    boxed::Box,
    collections::BTreeMap,
    ffi::CString,
    string::String,
    vec::Vec,
};
use core::ffi::CStr;

#[derive(Clone, Default)]
pub struct LocalizedCStr {
    pub jpn: Option<&'static CStr>,
    pub eng: Option<&'static CStr>,
    pub cht: Option<&'static CStr>,
    pub chs: Option<&'static CStr>,
    pub fallback: Option<&'static CStr>,
}

impl LocalizedCStr {
    /// GU 1.4 language codes: 0=jpn, 1=eng, 2=fre, 3=spa, 4=ger, 5=ita, 7=chT, 8=chS
    pub fn pick(&self, lang: usize) -> Option<&'static CStr> {
        let primary = match lang {
            0 => self.jpn,
            7 => self.cht.or(self.chs),
            8 => self.chs.or(self.cht),
            _ => self.eng,
        };
        primary
            .or(self.chs)
            .or(self.eng)
            .or(self.jpn)
            .or(self.cht)
            .or(self.fallback)
    }
}

#[derive(Clone)]
pub struct OtArmorEntry {
    pub id: u16,
    pub sort_id: u16,
    pub model_id: u8,
    pub rarity: u8,
    pub price: u32,
    pub enable_head: u8,
    pub enable_body: u8,
    pub head_def: u16,
    pub head_res: [i8; 5],
    pub body_def: u16,
    pub body_res: [i8; 5],
    pub icon_color: u8,
    pub flag: u8,
    pub pigment: u8,
    pub head_mask: u8,
    pub body_mask: u8,
    pub head_name: LocalizedCStr,
    pub head_desc: LocalizedCStr,
    pub body_name: LocalizedCStr,
    pub body_desc: LocalizedCStr,
    pub craft: Option<OtArmorCraft>,
}

#[derive(Clone, Copy)]
pub struct OtArmorCraft {
    pub rank: u16,
    pub key_items: [u16; 3],
    pub head_items: [(u16, u16); 3],
    pub body_items: [(u16, u16); 3],
}

#[derive(Clone)]
pub struct OtWeaponEntry {
    pub id: u16,
    pub sort_id: u16,
    pub model_id: u16,
    pub se_model_id: u16,
    pub attack_type: u8,
    pub sharpness: u8,
    pub element: u8,
    pub balance_type: u8,
    pub melee_atk: i16,
    pub melee_aff: i8,
    pub melee_elem: i16,
    pub range_atk: i16,
    pub range_aff: i8,
    pub range_elem: i16,
    pub icon_color: u8,
    pub defense_bonus: u8,
    pub rarity: u8,
    pub price: u32,
    pub name: LocalizedCStr,
    pub desc: LocalizedCStr,
    pub craft: Option<OtWeaponCraft>,
}

#[derive(Clone, Copy)]
pub struct OtWeaponCraft {
    pub rank: u16,
    pub key_items: [u16; 3],
    pub items: [(u16, u16); 3],
}

pub struct ParsedManifest {
    pub armor: Vec<OtArmorEntry>,
    pub weapons: Vec<OtWeaponEntry>,
}

// =========================================================================
// Minimal RFC 8259 JSON parser (no_std)
// =========================================================================

enum JVal {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(BTreeMap<String, JVal>),
}

impl JVal {
    fn as_obj(&self) -> Option<&BTreeMap<String, JVal>> {
        match self {
            JVal::Obj(m) => Some(m),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[JVal]> {
        match self {
            JVal::Arr(v) => Some(v),
            _ => None,
        }
    }
    fn as_i64(&self) -> Option<i64> {
        match self {
            JVal::Int(n) => Some(*n),
            JVal::Bool(b) => Some(i64::from(*b)),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            JVal::Str(s) => Some(s),
            _ => None,
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while self.i < self.b.len() {
            match self.b[self.i] {
                b' ' | b'\t' | b'\r' | b'\n' => self.i += 1,
                _ => break,
            }
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.b.get(self.i).copied()
    }

    fn parse_val(&mut self) -> Option<JVal> {
        match self.peek()? {
            b'{' => self.parse_obj(),
            b'[' => self.parse_arr(),
            b'"' => self.parse_str().map(JVal::Str),
            b't' if self.b[self.i..].starts_with(b"true") => {
                self.i += 4;
                Some(JVal::Bool(true))
            }
            b'f' if self.b[self.i..].starts_with(b"false") => {
                self.i += 5;
                Some(JVal::Bool(false))
            }
            b'n' if self.b[self.i..].starts_with(b"null") => {
                self.i += 4;
                Some(JVal::Null)
            }
            b'-' | b'0'..=b'9' => self.parse_num(),
            _ => None,
        }
    }

    fn parse_obj(&mut self) -> Option<JVal> {
        self.i += 1; // '{'
        let mut map = BTreeMap::new();
        if self.peek()? == b'}' {
            self.i += 1;
            return Some(JVal::Obj(map));
        }
        loop {
            if self.peek()? != b'"' {
                return None;
            }
            let k = self.parse_str()?;
            if self.peek()? != b':' {
                return None;
            }
            self.i += 1;
            let v = self.parse_val()?;
            map.insert(k, v);
            match self.peek()? {
                b',' => self.i += 1,
                b'}' => {
                    self.i += 1;
                    return Some(JVal::Obj(map));
                }
                _ => return None,
            }
        }
    }

    fn parse_arr(&mut self) -> Option<JVal> {
        self.i += 1; // '['
        let mut v = Vec::new();
        if self.peek()? == b']' {
            self.i += 1;
            return Some(JVal::Arr(v));
        }
        loop {
            v.push(self.parse_val()?);
            match self.peek()? {
                b',' => self.i += 1,
                b']' => {
                    self.i += 1;
                    return Some(JVal::Arr(v));
                }
                _ => return None,
            }
        }
    }

    fn parse_str(&mut self) -> Option<String> {
        self.i += 1; // '"'
        let mut out = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            if c == b'"' {
                self.i += 1;
                return Some(out);
            }
            if c == b'\\' {
                self.i += 1;
                let esc = *self.b.get(self.i)?;
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = core::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
                        self.i += 4;
                        let code = u16::from_str_radix(hex, 16).ok()?;
                        if (0xD800..=0xDBFF).contains(&code)
                            && self.b.get(self.i..self.i + 2) == Some(b"\\u")
                        {
                            self.i += 2;
                            let hex2 =
                                core::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
                            self.i += 4;
                            let low = u16::from_str_radix(hex2, 16).ok()?;
                            let cp = 0x10000
                                + (((u32::from(code) - 0xD800) << 10)
                                    | (u32::from(low) - 0xDC00));
                            out.push(char::from_u32(cp)?);
                        } else {
                            out.push(char::from_u32(u32::from(code))?);
                        }
                    }
                    _ => return None,
                }
            } else {
                // Fast UTF-8 slice copy up to next '"' or '\\'
                let start = self.i;
                while self.i < self.b.len()
                    && self.b[self.i] != b'"'
                    && self.b[self.i] != b'\\'
                {
                    self.i += 1;
                }
                let seg = core::str::from_utf8(&self.b[start..self.i]).ok()?;
                out.push_str(seg);
            }
        }
        None
    }

    fn parse_num(&mut self) -> Option<JVal> {
        let start = self.i;
        if self.b[self.i] == b'-' {
            self.i += 1;
        }
        while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
            self.i += 1;
        }
        let int_end = self.i;
        if self.i < self.b.len() && self.b[self.i] == b'.' {
            self.i += 1;
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
            }
        }
        if self.i < self.b.len() && matches!(self.b[self.i], b'e' | b'E') {
            self.i += 1;
            if self.i < self.b.len() && matches!(self.b[self.i], b'+' | b'-') {
                self.i += 1;
            }
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
            }
        }
        let s = core::str::from_utf8(&self.b[start..int_end]).ok()?;
        let v = s.parse::<i64>().ok()?;
        Some(JVal::Int(v))
    }
}

fn leak_cstr(s: &str) -> Option<&'static CStr> {
    let cs = CString::new(s).ok()?;
    Some(Box::leak(cs.into_boxed_c_str()))
}

fn parse_localized(v: Option<&JVal>) -> LocalizedCStr {
    let mut loc = LocalizedCStr::default();
    let Some(v) = v else {
        return loc;
    };
    if let Some(s) = v.as_str() {
        let cs = leak_cstr(s);
        loc.fallback = cs;
        loc.chs = cs;
        return loc;
    }
    if let Some(m) = v.as_obj() {
        loc.jpn = m.get("jpn").and_then(JVal::as_str).and_then(leak_cstr);
        loc.eng = m.get("eng").and_then(JVal::as_str).and_then(leak_cstr);
        loc.cht = m.get("chT").and_then(JVal::as_str).and_then(leak_cstr);
        loc.chs = m.get("chS").and_then(JVal::as_str).and_then(leak_cstr);
        loc.fallback = m.get("default").and_then(JVal::as_str).and_then(leak_cstr);
    }
    loc
}

fn get_i64(m: &BTreeMap<String, JVal>, k: &str, default: i64) -> i64 {
    m.get(k).and_then(JVal::as_i64).unwrap_or(default)
}

fn parse_res5(v: Option<&JVal>) -> [i8; 5] {
    let mut out = [0i8; 5];
    if let Some(arr) = v.and_then(JVal::as_arr) {
        for (dst, src) in out.iter_mut().zip(arr.iter()) {
            *dst = src.as_i64().unwrap_or(0).clamp(-128, 127) as i8;
        }
    }
    out
}

fn parse_u16_3(v: Option<&JVal>) -> [u16; 3] {
    let mut out = [0u16; 3];
    if let Some(arr) = v.and_then(JVal::as_arr) {
        for (dst, src) in out.iter_mut().zip(arr.iter()) {
            *dst = src.as_i64().unwrap_or(0).clamp(0, 65535) as u16;
        }
    }
    out
}

fn parse_pairs3(v: Option<&JVal>) -> [(u16, u16); 3] {
    let mut out = [(0u16, 0u16); 3];
    if let Some(arr) = v.and_then(JVal::as_arr) {
        for (dst, src) in out.iter_mut().zip(arr.iter()) {
            if let Some(pair) = src.as_arr()
                && pair.len() >= 2
            {
                let item = pair[0].as_i64().unwrap_or(0).clamp(0, 65535) as u16;
                let qty = pair[1].as_i64().unwrap_or(0).clamp(0, 65535) as u16;
                *dst = (item, qty);
            }
        }
    }
    out
}

pub fn parse_manifest(bytes: &[u8]) -> Option<ParsedManifest> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let mut p = Parser { b: bytes, i: 0 };
    let root = p.parse_val()?;
    let obj = root.as_obj()?;
    let mut armor = Vec::new();
    let mut weapons = Vec::new();

    if let Some(arr) = obj.get("armor").and_then(JVal::as_arr) {
        for item in arr {
            let Some(m) = item.as_obj() else { continue };
            let id = get_i64(m, "id", 0);
            if !(527..=65534).contains(&id) {
                continue;
            }
            let craft = m.get("craft").and_then(JVal::as_obj).map(|cm| OtArmorCraft {
                rank: get_i64(cm, "rank", 2) as u16,
                key_items: parse_u16_3(cm.get("key_items")),
                head_items: parse_pairs3(cm.get("head_items")),
                body_items: parse_pairs3(cm.get("body_items")),
            });
            armor.push(OtArmorEntry {
                id: id as u16,
                sort_id: get_i64(m, "sort_id", id) as u16,
                model_id: get_i64(m, "model_id", 0).clamp(0, 249) as u8,
                rarity: get_i64(m, "rarity", 9).clamp(0, 11) as u8,
                price: get_i64(m, "price", 1600).max(0) as u32,
                enable_head: get_i64(m, "enable_head", 1) as u8,
                enable_body: get_i64(m, "enable_body", 1) as u8,
                head_def: get_i64(m, "head_def", 150).clamp(0, 999) as u16,
                head_res: parse_res5(m.get("head_res")),
                body_def: get_i64(m, "body_def", 270).clamp(0, 999) as u16,
                body_res: parse_res5(m.get("body_res")),
                icon_color: get_i64(m, "icon_color", 1) as u8,
                flag: get_i64(m, "flag", 0) as u8,
                pigment: get_i64(m, "pigment", 1) as u8,
                head_mask: get_i64(m, "head_mask", 0) as u8,
                body_mask: get_i64(m, "body_mask", 0) as u8,
                head_name: parse_localized(m.get("head_name")),
                head_desc: parse_localized(m.get("head_desc")),
                body_name: parse_localized(m.get("body_name")),
                body_desc: parse_localized(m.get("body_desc")),
                craft,
            });
        }
    }

    if let Some(arr) = obj.get("weapons").and_then(JVal::as_arr) {
        for item in arr {
            let Some(m) = item.as_obj() else { continue };
            let id = get_i64(m, "id", 0);
            if !(509..=65534).contains(&id) {
                continue;
            }
            let model_id = get_i64(m, "model_id", 0).clamp(0, 249) as u16;
            let craft = m.get("craft").and_then(JVal::as_obj).map(|cm| OtWeaponCraft {
                rank: get_i64(cm, "rank", 2) as u16,
                key_items: parse_u16_3(cm.get("key_items")),
                items: parse_pairs3(cm.get("items")),
            });
            weapons.push(OtWeaponEntry {
                id: id as u16,
                sort_id: get_i64(m, "sort_id", id) as u16,
                model_id,
                se_model_id: get_i64(m, "se_model_id", i64::from(model_id)).clamp(0, 249) as u16,
                attack_type: get_i64(m, "attack_type", 0) as u8,
                sharpness: get_i64(m, "sharpness", 5) as u8,
                element: get_i64(m, "element", 0) as u8,
                balance_type: get_i64(m, "balance_type", 0) as u8,
                melee_atk: get_i64(m, "melee_atk", 180) as i16,
                melee_aff: get_i64(m, "melee_aff", 0).clamp(-100, 100) as i8,
                melee_elem: get_i64(m, "melee_elem", 0) as i16,
                range_atk: get_i64(m, "range_atk", 180) as i16,
                range_aff: get_i64(m, "range_aff", 0).clamp(-100, 100) as i8,
                range_elem: get_i64(m, "range_elem", 0) as i16,
                icon_color: get_i64(m, "icon_color", 1) as u8,
                defense_bonus: get_i64(m, "defense_bonus", 0) as u8,
                rarity: get_i64(m, "rarity", 9).clamp(0, 11) as u8,
                price: get_i64(m, "price", 3800).max(0) as u32,
                name: parse_localized(m.get("name")),
                desc: parse_localized(m.get("desc")),
                craft,
            });
        }
    }

    Some(ParsedManifest { armor, weapons })
}
