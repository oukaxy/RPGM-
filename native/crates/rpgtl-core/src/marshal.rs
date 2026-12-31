use std::collections::HashMap;
use std::rc::Rc;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use num_bigint::{BigInt, Sign};
use serde_json::{Map, Number, Value};

use crate::error::RpgtlError;

const MAX_DEPTH: usize = 64;

#[inline]
fn is_ascii(b: &[u8]) -> bool {
    b.is_ascii()
}

#[inline]
fn b64_enc(b: &[u8]) -> String {
    B64.encode(b)
}

#[inline]
fn b64_dec(s: &str) -> Result<Vec<u8>, RpgtlError> {
    B64.decode(s)
        .map_err(|e| RpgtlError::Marshal(format!("base64 tidak valid: {e}")))
}

/// Internal ref-counted AST used during Marshal decoding so `self.objs` backreference
/// slots are O(1) `Rc::clone` instead of multiplicative deep `Value::clone`s.
#[derive(Clone)]
enum MVal {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    Arr(Vec<Rc<MVal>>),
    Obj(Vec<(String, Rc<MVal>)>),
}

impl MVal {

    fn as_i64(&self) -> Option<i64> {
        match self {
            MVal::Int(i) => Some(*i),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            MVal::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    fn into_value(rc: Rc<MVal>) -> Value {
        let m = Rc::try_unwrap(rc).unwrap_or_else(|shared| (*shared).clone());
        match m {
            MVal::Null => Value::Null,
            MVal::Bool(b) => Value::Bool(b),
            MVal::Int(i) => Value::Number(Number::from(i)),
            MVal::Str(s) => Value::String(s),
            MVal::Arr(a) => Value::Array(a.into_iter().map(Self::into_value).collect()),
            MVal::Obj(entries) => {
                let mut map = Map::with_capacity(entries.len());
                for (k, v) in entries {
                    map.insert(k, Self::into_value(v));
                }
                Value::Object(map)
            }
        }
    }
}

enum Inner {
    Str { bytes: Vec<u8>, idx: usize },
    UserDef { cls: Rc<str>, bytes: Vec<u8> },
    Regexp { src: Vec<u8>, opts: u8 },
    Val { val: Rc<MVal>, idx: Option<usize> },
}

struct Reader<'a> {
    u8s: &'a [u8],
    p: usize,
    syms: Vec<Rc<str>>,
    objs: Vec<Option<Rc<MVal>>>,
}

impl<'a> Reader<'a> {
    #[inline]
    fn byte(&mut self) -> Result<u8, RpgtlError> {
        if self.p >= self.u8s.len() {
            return Err(RpgtlError::Marshal("data terpotong".to_string()));
        }
        let b = self.u8s[self.p];
        self.p += 1;
        Ok(b)
    }

    #[inline]
    fn raw(&mut self, n: usize) -> Result<&'a [u8], RpgtlError> {
        let end = self
            .p
            .checked_add(n)
            .ok_or_else(|| RpgtlError::Marshal("data terpotong".to_string()))?;
        if end > self.u8s.len() {
            return Err(RpgtlError::Marshal("data terpotong".to_string()));
        }
        let slice = &self.u8s[self.p..end];
        self.p = end;
        Ok(slice)
    }

    fn long(&mut self) -> Result<i64, RpgtlError> {
        let c = self.byte()? as i8 as i64;
        if c == 0 {
            return Ok(0);
        }
        if c > 4 {
            return Ok(c - 5);
        }
        if c < -4 {
            return Ok(c + 5);
        }
        let n = c.unsigned_abs() as usize;
        if n > 8 {
            return Err(RpgtlError::Marshal("integer terlalu besar".to_string()));
        }
        let bs = self.raw(n)?;
        let mut v: i64 = 0;
        for (i, &b) in bs.iter().enumerate() {
            v |= (b as i64) << (8 * i);
        }
        if c > 0 || n == 8 {
            Ok(v)
        } else {
            Ok(v - (1i64 << (8 * n)))
        }
    }

    #[inline]
    fn len_usize(&mut self) -> Result<usize, RpgtlError> {
        let v = self.long()?;
        usize::try_from(v).map_err(|_| RpgtlError::Marshal("panjang negatif".to_string()))
    }

    #[inline]
    fn bytes(&mut self) -> Result<Vec<u8>, RpgtlError> {
        let n = self.len_usize()?;
        Ok(self.raw(n)?.to_vec())
    }

    fn sym_name(&mut self, depth: usize) -> Result<Rc<str>, RpgtlError> {
        if depth > MAX_DEPTH {
            return Err(RpgtlError::Marshal(
                "kedalaman Marshal melebihi batas".to_string(),
            ));
        }
        let mut t = self.byte()?;
        let mut iv = false;
        if t == 0x49 {
            iv = true;
            t = self.byte()?;
        }
        if t == 0x3b {
            let idx = self.len_usize()?;
            return self
                .syms
                .get(idx)
                .cloned()
                .ok_or_else(|| RpgtlError::Marshal("simbol tidak dikenal".to_string()));
        }
        if t != 0x3a {
            return Err(RpgtlError::Marshal("simbol tidak valid".to_string()));
        }
        let n = self.len_usize()?;
        let b = self.raw(n)?;
        let name: Rc<str> = Rc::from(String::from_utf8_lossy(b).as_ref());
        self.syms.push(Rc::clone(&name));
        if iv {
            let count = self.len_usize()?;
            for _ in 0..count {
                let _ = self.sym_name(depth + 1)?;
                let _ = self.read(depth + 1)?;
            }
        }
        Ok(name)
    }

    fn iv_to_mval(iv: Vec<(Rc<str>, Rc<MVal>)>) -> Rc<MVal> {
        Rc::new(MVal::Arr(
            iv.into_iter()
                .map(|(k, v)| Rc::new(MVal::Arr(vec![Rc::new(MVal::Str(k.to_string())), v])))
                .collect(),
        ))
    }

    fn str_view(b: &[u8], iv: Vec<(Rc<str>, Rc<MVal>)>) -> Rc<MVal> {
        if iv.len() == 1 && iv[0].0.as_ref() == "E" {
            match iv[0].1.as_ref() {
                MVal::Bool(true) => {
                    if let Ok(s) = std::str::from_utf8(b) {
                        return Rc::new(MVal::Str(s.to_string()));
                    }
                }
                MVal::Bool(false) if is_ascii(b) => {
                    let ascii = std::str::from_utf8(b).unwrap().to_string();
                    return Rc::new(MVal::Obj(vec![(
                        "__a".to_string(),
                        Rc::new(MVal::Str(ascii)),
                    )]));
                }
                _ => {}
            }
        }
        let mut entries = Vec::with_capacity(if iv.is_empty() { 1 } else { 2 });
        entries.push(("__s".to_string(), Rc::new(MVal::Str(b64_enc(b)))));
        if !iv.is_empty() {
            entries.push(("__iv".to_string(), Self::iv_to_mval(iv)));
        }
        Rc::new(MVal::Obj(entries))
    }

    fn hash_view(pairs: Vec<(Rc<MVal>, Rc<MVal>)>, def: Option<Rc<MVal>>) -> Rc<MVal> {
        let all_int = pairs.iter().all(|(k, _)| k.as_i64().is_some());
        let all_safe_str = pairs
            .iter()
            .all(|(k, _)| k.as_str().is_some_and(|s| !s.starts_with("__")));

        let mut entries = Vec::with_capacity(pairs.len() + 3);
        if all_int {
            entries.push(("__h".to_string(), Rc::new(MVal::Str("i".to_string()))));
            let mut keys_with_idx: Vec<(Option<u32>, String)> = Vec::with_capacity(pairs.len());
            let mut in_order = true;
            let mut prev_key: Option<(Option<u32>, &str)> = None;
            let mut keyed: Vec<(String, Rc<MVal>)> = Vec::with_capacity(pairs.len());
            for (k, v) in pairs {
                let n = k.as_i64().unwrap();
                let ks = n.to_string();
                let ord_key = u32::try_from(n).ok();
                if let Some((pp, _)) = prev_key {
                    let cmp = match (pp, ord_key) {
                        (Some(a), Some(b)) => a.cmp(&b),
                        (Some(_), None) => std::cmp::Ordering::Less,
                        (None, Some(_)) => std::cmp::Ordering::Greater,
                        (None, None) => std::cmp::Ordering::Equal,
                    };
                    if cmp == std::cmp::Ordering::Greater {
                        in_order = false;
                    }
                }
                prev_key = Some((ord_key, ""));
                keys_with_idx.push((ord_key, ks.clone()));
                keyed.push((ks, v));
            }
            for (ks, v) in keyed {
                entries.push((ks, v));
            }
            if !in_order {
                // JS Object.keys places non-negative u32 indices sorted ascending first.
                let want = keys_with_idx
                    .into_iter()
                    .map(|(_, s)| Rc::new(MVal::Str(s)))
                    .collect();
                entries.push(("__ord".to_string(), Rc::new(MVal::Arr(want))));
            }
        } else if all_safe_str {
            entries.push(("__h".to_string(), Rc::new(MVal::Str("s".to_string()))));
            let mut seen_dups = false;
            let mut seen_set: Vec<&str> = Vec::new();
            let mut raw_pairs: Vec<(String, Rc<MVal>)> = Vec::with_capacity(pairs.len());
            for (k, v) in pairs {
                let s = k.as_str().unwrap().to_string();
                if raw_pairs.len() < 64 {
                    if raw_pairs.iter().any(|(ek, _)| ek == &s) {
                        seen_dups = true;
                    }
                } else {
                    let _ = &mut seen_set;
                }
                raw_pairs.push((s, v));
            }
            // Match exact JS key order (if duplicate keys exist, insertion order differs).
            let mut dedup_idx: HashMap<String, usize> = HashMap::new();
            for (ks, v) in raw_pairs {
                if let Some(&pos) = dedup_idx.get(&ks) {
                    entries[pos].1 = v;
                    seen_dups = true;
                } else {
                    dedup_idx.insert(ks.clone(), entries.len());
                    entries.push((ks, v));
                }
            }
            let _ = seen_dups;
        } else {
            let hp = pairs
                .into_iter()
                .map(|(k, v)| Rc::new(MVal::Arr(vec![k, v])))
                .collect();
            entries.push(("__hp".to_string(), Rc::new(MVal::Arr(hp))));
        }

        if let Some(d) = def {
            entries.push(("__hd".to_string(), d));
        }
        Rc::new(MVal::Obj(entries))
    }

    fn body(&mut self, t: u8, ivp: bool, depth: usize) -> Result<Inner, RpgtlError> {
        match t {
            0x22 => {
                if ivp {
                    let b = self.bytes()?;
                    let idx = self.objs.len();
                    self.objs.push(None);
                    Ok(Inner::Str { bytes: b, idx })
                } else {
                    let n = self.len_usize()?;
                    let b = self.raw(n)?;
                    let v = Rc::new(MVal::Obj(vec![(
                        "__s".to_string(),
                        Rc::new(MVal::Str(b64_enc(b))),
                    )]));
                    let idx = self.objs.len();
                    self.objs.push(Some(Rc::clone(&v)));
                    Ok(Inner::Val {
                        val: v,
                        idx: Some(idx),
                    })
                }
            }
            0x66 => {
                let n = self.len_usize()?;
                let b = self.raw(n)?;
                let v = Rc::new(MVal::Obj(vec![(
                    "__f".to_string(),
                    Rc::new(MVal::Str(String::from_utf8_lossy(b).into_owned())),
                )]));
                let idx = self.objs.len();
                self.objs.push(Some(Rc::clone(&v)));
                Ok(Inner::Val {
                    val: v,
                    idx: Some(idx),
                })
            }
            0x6c => {
                let sign_b = self.byte()?;
                let n = self
                    .len_usize()?
                    .checked_mul(2)
                    .ok_or_else(|| RpgtlError::Marshal("bignum overflow".to_string()))?;
                let b = self.raw(n)?;
                let sign = if sign_b == 0x2d {
                    Sign::Minus
                } else {
                    Sign::Plus
                };
                let big = BigInt::from_bytes_le(sign, b);
                let v = Rc::new(MVal::Obj(vec![(
                    "__big".to_string(),
                    Rc::new(MVal::Str(big.to_string())),
                )]));
                let idx = self.objs.len();
                self.objs.push(Some(Rc::clone(&v)));
                Ok(Inner::Val {
                    val: v,
                    idx: Some(idx),
                })
            }
            0x5b => {
                let idx = self.objs.len();
                self.objs.push(None);
                let n = self.len_usize()?;
                let mut a = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    a.push(self.read(depth + 1)?);
                }
                let v = Rc::new(MVal::Arr(a));
                self.objs[idx] = Some(Rc::clone(&v));
                Ok(Inner::Val {
                    val: v,
                    idx: Some(idx),
                })
            }
            0x7b | 0x7d => {
                let idx = self.objs.len();
                self.objs.push(None);
                let n = self.len_usize()?;
                let mut pairs = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    let k = self.read(depth + 1)?;
                    let val = self.read(depth + 1)?;
                    pairs.push((k, val));
                }
                let def = if t == 0x7d {
                    Some(self.read(depth + 1)?)
                } else {
                    None
                };
                let v = Self::hash_view(pairs, def);
                self.objs[idx] = Some(Rc::clone(&v));
                Ok(Inner::Val {
                    val: v,
                    idx: Some(idx),
                })
            }
            0x6f => {
                let cls = self.sym_name(depth + 1)?;
                let idx = self.objs.len();
                self.objs.push(None);
                let n = self.len_usize()?;
                let mut o = Vec::with_capacity(n.min(4096) + 1);
                o.push(("__c".to_string(), Rc::new(MVal::Str(cls.to_string()))));
                for _ in 0..n {
                    let k = self.sym_name(depth + 1)?;
                    let field = if let Some(s) = k.strip_prefix('@') {
                        s.to_string()
                    } else {
                        let mut f = String::with_capacity(k.len() + 1);
                        f.push('~');
                        f.push_str(&k);
                        f
                    };
                    o.push((field, self.read(depth + 1)?));
                }
                let v = Rc::new(MVal::Obj(o));
                self.objs[idx] = Some(Rc::clone(&v));
                Ok(Inner::Val {
                    val: v,
                    idx: Some(idx),
                })
            }
            0x75 => {
                let cls = self.sym_name(depth + 1)?;
                if ivp {
                    let b = self.bytes()?;
                    Ok(Inner::UserDef { cls, bytes: b })
                } else {
                    let n = self.len_usize()?;
                    let b = self.raw(n)?;
                    let v = Rc::new(MVal::Obj(vec![
                        ("__u".to_string(), Rc::new(MVal::Str(cls.to_string()))),
                        ("b64".to_string(), Rc::new(MVal::Str(b64_enc(b)))),
                    ]));
                    let idx = self.objs.len();
                    self.objs.push(Some(Rc::clone(&v)));
                    Ok(Inner::Val {
                        val: v,
                        idx: Some(idx),
                    })
                }
            }
            0x55 => {
                let cls = self.sym_name(depth + 1)?;
                let idx = self.objs.len();
                self.objs.push(None);
                let val = self.read(depth + 1)?;
                let v = Rc::new(MVal::Obj(vec![
                    ("__U".to_string(), Rc::new(MVal::Str(cls.to_string()))),
                    ("v".to_string(), val),
                ]));
                self.objs[idx] = Some(Rc::clone(&v));
                Ok(Inner::Val {
                    val: v,
                    idx: Some(idx),
                })
            }
            0x63 | 0x6d | 0x4d => {
                let n = self.len_usize()?;
                let b = self.raw(n)?;
                let v = Rc::new(MVal::Obj(vec![
                    ("__k".to_string(), Rc::new(MVal::Str((t as char).to_string()))),
                    (
                        "n".to_string(),
                        Rc::new(MVal::Str(String::from_utf8_lossy(b).into_owned())),
                    ),
                ]));
                let idx = self.objs.len();
                self.objs.push(Some(Rc::clone(&v)));
                Ok(Inner::Val {
                    val: v,
                    idx: Some(idx),
                })
            }
            0x2f => {
                if ivp {
                    let src = self.bytes()?;
                    let opts = self.byte()?;
                    Ok(Inner::Regexp { src, opts })
                } else {
                    let n = self.len_usize()?;
                    let src = self.raw(n)?;
                    let opts = self.byte()?;
                    let v = Rc::new(MVal::Obj(vec![
                        ("__re".to_string(), Rc::new(MVal::Str(b64_enc(src)))),
                        ("o".to_string(), Rc::new(MVal::Int(opts as i64))),
                    ]));
                    let idx = self.objs.len();
                    self.objs.push(Some(Rc::clone(&v)));
                    Ok(Inner::Val {
                        val: v,
                        idx: Some(idx),
                    })
                }
            }
            _ => Err(RpgtlError::Marshal(format!(
                "tipe Marshal belum didukung: 0x{t:02x}"
            ))),
        }
    }

    fn finish(&mut self, inner: Inner, iv: Vec<(Rc<str>, Rc<MVal>)>) -> Result<Rc<MVal>, RpgtlError> {
        match inner {
            Inner::Str { bytes, idx } => {
                let v = Self::str_view(&bytes, iv);
                self.objs[idx] = Some(Rc::clone(&v));
                Ok(v)
            }
            Inner::UserDef { cls, bytes } => {
                let mut m = Vec::with_capacity(if iv.is_empty() { 2 } else { 3 });
                m.push(("__u".to_string(), Rc::new(MVal::Str(cls.to_string()))));
                m.push(("b64".to_string(), Rc::new(MVal::Str(b64_enc(&bytes)))));
                if !iv.is_empty() {
                    m.push(("__iv".to_string(), Self::iv_to_mval(iv)));
                }
                let v = Rc::new(MVal::Obj(m));
                self.objs.push(Some(Rc::clone(&v)));
                Ok(v)
            }
            Inner::Regexp { src, opts } => {
                let mut m = Vec::with_capacity(if iv.is_empty() { 2 } else { 3 });
                m.push(("__re".to_string(), Rc::new(MVal::Str(b64_enc(&src)))));
                m.push(("o".to_string(), Rc::new(MVal::Int(opts as i64))));
                if !iv.is_empty() {
                    m.push(("__iv".to_string(), Self::iv_to_mval(iv)));
                }
                let v = Rc::new(MVal::Obj(m));
                self.objs.push(Some(Rc::clone(&v)));
                Ok(v)
            }
            Inner::Val { mut val, idx } => {
                if !iv.is_empty() {
                    let is_obj = matches!(val.as_ref(), MVal::Obj(_));
                    if !is_obj {
                        return Err(RpgtlError::Marshal(
                            "ivar pada tipe ini belum didukung".to_string(),
                        ));
                    }
                    let obj = Rc::make_mut(&mut val);
                    if let MVal::Obj(ref mut entries) = obj {
                        entries.push(("__iv".to_string(), Self::iv_to_mval(iv)));
                    }
                    if let Some(i) = idx {
                        self.objs[i] = Some(Rc::clone(&val));
                    }
                }
                Ok(val)
            }
        }
    }

    fn read(&mut self, depth: usize) -> Result<Rc<MVal>, RpgtlError> {
        if depth > MAX_DEPTH {
            return Err(RpgtlError::Marshal(
                "kedalaman Marshal melebihi batas".to_string(),
            ));
        }
        let t = self.byte()?;
        match t {
            0x30 => Ok(Rc::new(MVal::Null)),
            0x54 => Ok(Rc::new(MVal::Bool(true))),
            0x46 => Ok(Rc::new(MVal::Bool(false))),
            0x69 => Ok(Rc::new(MVal::Int(self.long()?))),
            0x3a | 0x3b => {
                self.p -= 1;
                let s = self.sym_name(depth + 1)?;
                Ok(Rc::new(MVal::Obj(vec![(
                    "__y".to_string(),
                    Rc::new(MVal::Str(s.to_string())),
                )])))
            }
            0x40 => {
                let i = self.len_usize()?;
                self.objs
                    .get(i)
                    .and_then(|o| o.as_ref().map(Rc::clone))
                    .ok_or_else(|| RpgtlError::Marshal("tautan objek tidak valid".to_string()))
            }
            0x49 => {
                if self.p < self.u8s.len() && self.u8s[self.p] == 0x3a {
                    self.p -= 1;
                    let s = self.sym_name(depth + 1)?;
                    return Ok(Rc::new(MVal::Obj(vec![(
                        "__y".to_string(),
                        Rc::new(MVal::Str(s.to_string())),
                    )])));
                }
                let inner_t = self.byte()?;
                let inner = self.body(inner_t, true, depth + 1)?;
                let n = self.len_usize()?;
                let mut iv = Vec::with_capacity(n);
                for _ in 0..n {
                    let k = self.sym_name(depth + 1)?;
                    let v = self.read(depth + 1)?;
                    iv.push((k, v));
                }
                self.finish(inner, iv)
            }
            _ => match self.body(t, false, depth + 1)? {
                Inner::Val { val, .. } => Ok(val),
                _ => Err(RpgtlError::Marshal("state internal tidak valid".to_string())),
            },
        }
    }
}

pub fn marshal_to_view(bytes: &[u8]) -> Result<Value, RpgtlError> {
    if bytes.len() < 2 || bytes[0] != 4 || bytes[1] != 8 {
        return Err(RpgtlError::Marshal("bukan data Marshal 4.8".to_string()));
    }
    let mut r = Reader {
        u8s: bytes,
        p: 2,
        syms: Vec::new(),
        objs: Vec::new(),
    };
    let root = r.read(0)?;
    drop(r.objs); // Release table refcounts so unshared nodes unwrap without cloning.
    drop(r.syms);
    Ok(MVal::into_value(root))
}

fn is_flonum(text: &str) -> bool {
    let Ok(x) = text.parse::<f64>() else {
        return false;
    };
    if !x.is_finite() {
        return false;
    }
    let bits = x.to_bits();
    let hi = (bits >> 32) as u32;
    let lo = bits as u32;
    if hi == 0 && lo == 0 {
        return true;
    }
    let t = (hi >> 28) & 7;
    (t == 3 || t == 4) && !(hi == 0x3000_0000 && lo == 0)
}

struct Writer {
    buf: Vec<u8>,
    n_obj: usize,
    sym_tab: HashMap<String, usize>,
    float_idx: HashMap<String, usize>,
}

impl Writer {
    #[inline]
    fn w8(&mut self, b: u8) {
        self.buf.push(b);
    }

    #[inline]
    fn w_raw(&mut self, u: &[u8]) {
        self.buf.extend_from_slice(u);
    }

    fn w_long(&mut self, x: i64) {
        if x == 0 {
            self.w8(0);
            return;
        }
        if x > 0 && x < 123 {
            self.w8((x + 5) as u8);
            return;
        }
        if x < 0 && x > -124 {
            self.w8(((x - 5) & 0xff) as u8);
            return;
        }
        let mut tmp = [0u8; 4];
        let mut len = 0usize;
        let mut v = x;
        for i in 1..=4i8 {
            tmp[len] = (v & 0xff) as u8;
            len += 1;
            v >>= 8;
            if v == 0 {
                self.w8(i as u8);
                break;
            }
            if v == -1 {
                self.w8((-i) as u8);
                break;
            }
        }
        self.w_raw(&tmp[..len]);
    }

    fn w_sym(&mut self, name: &str) {
        if let Some(&idx) = self.sym_tab.get(name) {
            self.w8(0x3b);
            self.w_long(idx as i64);
            return;
        }
        let b = name.as_bytes();
        let ascii = is_ascii(b);
        if !ascii {
            self.w8(0x49);
        }
        self.w8(0x3a);
        self.w_long(b.len() as i64);
        self.w_raw(b);
        let next = self.sym_tab.len();
        self.sym_tab.insert(name.to_string(), next);
        if !ascii {
            self.w_long(1);
            self.w_sym("E");
            self.w8(0x54);
        }
    }

    fn w_sym_ivar(&mut self, name: &str) {
        if let Some(s) = name.strip_prefix('~') {
            self.w_sym(s);
            return;
        }
        // Fast stack path avoids format!("@{name}") heap allocation for typical field names.
        if name.len() < 64 {
            let mut buf = [0u8; 64];
            buf[0] = b'@';
            buf[1..1 + name.len()].copy_from_slice(name.as_bytes());
            if let Ok(sym) = std::str::from_utf8(&buf[..1 + name.len()]) {
                self.w_sym(sym);
                return;
            }
        }
        let mut s = String::with_capacity(name.len() + 1);
        s.push('@');
        s.push_str(name);
        self.w_sym(&s);
    }

    fn w_iv(&mut self, iv: &[(&str, &Value)], depth: usize) -> Result<(), RpgtlError> {
        self.w_long(iv.len() as i64);
        for (k, v) in iv {
            self.w_sym(k);
            self.w(v, depth + 1)?;
        }
        Ok(())
    }

    fn parse_iv<'a>(v: Option<&'a Value>) -> Result<Vec<(&'a str, &'a Value)>, RpgtlError> {
        let Some(val) = v else {
            return Ok(Vec::new());
        };
        let arr = val
            .as_array()
            .ok_or_else(|| RpgtlError::Marshal("__iv harus array".to_string()))?;
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            let pair = item
                .as_array()
                .ok_or_else(|| RpgtlError::Marshal("elemen __iv harus pasangan [k, v]".to_string()))?;
            if pair.len() != 2 {
                return Err(RpgtlError::Marshal("elemen __iv harus panjang 2".to_string()));
            }
            let k = pair[0]
                .as_str()
                .ok_or_else(|| RpgtlError::Marshal("kunci __iv harus string".to_string()))?;
            out.push((k, &pair[1]));
        }
        Ok(out)
    }

    #[inline]
    fn w_str_enc(&mut self, b: &[u8], utf8: bool) {
        self.w8(0x49);
        self.w8(0x22);
        self.w_long(b.len() as i64);
        self.w_raw(b);
        self.n_obj += 1;
        self.w_long(1);
        self.w_sym("E");
        self.w8(if utf8 { 0x54 } else { 0x46 });
    }

    fn w_str(&mut self, b: &[u8], iv: &[(&str, &Value)], depth: usize) -> Result<(), RpgtlError> {
        if !iv.is_empty() {
            self.w8(0x49);
        }
        self.w8(0x22);
        self.w_long(b.len() as i64);
        self.w_raw(b);
        self.n_obj += 1;
        if !iv.is_empty() {
            self.w_iv(iv, depth)?;
        }
        Ok(())
    }

    fn w_big_val(&mut self, big: &BigInt) {
        let (sign, mut bs) = big.to_bytes_le();
        if sign == Sign::NoSign {
            bs.clear();
        }
        if bs.len() % 2 != 0 {
            bs.push(0);
        }
        self.n_obj += 1;
        self.w8(0x6c);
        self.w8(if sign == Sign::Minus { 0x2d } else { 0x2b });
        self.w_long((bs.len() / 2) as i64);
        self.w_raw(&bs);
    }

    fn w_big(&mut self, text: &str) -> Result<(), RpgtlError> {
        let big: BigInt = text
            .parse()
            .map_err(|_| RpgtlError::Marshal(format!("bignum tidak valid: {text}")))?;
        self.w_big_val(&big);
        Ok(())
    }

    fn w_ruby_object(&mut self, o: &Map<String, Value>, cls: &str, depth: usize) -> Result<(), RpgtlError> {
        if o.contains_key("__iv") {
            return Err(RpgtlError::Marshal(
                "ivar pada objek belum didukung".to_string(),
            ));
        }
        self.n_obj += 1;
        self.w8(0x6f);
        self.w_sym(cls);
        let field_count = o.len() - usize::from(o.contains_key("__c"));
        self.w_long(field_count as i64);
        for (k, v) in o.iter() {
            if k == "__c" {
                continue;
            }
            self.w_sym_ivar(k);
            self.w(v, depth + 1)?;
        }
        Ok(())
    }

    fn w_obj(&mut self, o: &Map<String, Value>, depth: usize) -> Result<(), RpgtlError> {
        // Fast path: "__c" is the first key in nearly every RPG Maker VX Ace object.
        if let Some(first_key) = o.keys().next() {
            if first_key == "__c" {
                let cls = o["__c"]
                    .as_str()
                    .ok_or_else(|| RpgtlError::Marshal("__c harus string".to_string()))?;
                return self.w_ruby_object(o, cls, depth);
            }
        }
        if let Some(c) = o.get("__c") {
            let cls = c
                .as_str()
                .ok_or_else(|| RpgtlError::Marshal("__c harus string".to_string()))?;
            return self.w_ruby_object(o, cls, depth);
        }
        if let Some(y) = o.get("__y") {
            let name = y
                .as_str()
                .ok_or_else(|| RpgtlError::Marshal("__y harus string".to_string()))?;
            self.w_sym(name);
            return Ok(());
        }
        if let Some(f) = o.get("__f") {
            let text = f
                .as_str()
                .ok_or_else(|| RpgtlError::Marshal("__f harus string".to_string()))?;
            let flo = is_flonum(text);
            if flo {
                if let Some(&idx) = self.float_idx.get(text) {
                    self.w8(0x40);
                    self.w_long(idx as i64);
                    return Ok(());
                }
                self.float_idx.insert(text.to_string(), self.n_obj);
            }
            self.n_obj += 1;
            let b = text.as_bytes();
            self.w8(0x66);
            self.w_long(b.len() as i64);
            self.w_raw(b);
            return Ok(());
        }
        if let Some(big) = o.get("__big") {
            let s = big
                .as_str()
                .ok_or_else(|| RpgtlError::Marshal("__big harus string".to_string()))?;
            return self.w_big(s);
        }
        if let Some(s) = o.get("__s") {
            let b = b64_dec(
                s.as_str()
                    .ok_or_else(|| RpgtlError::Marshal("__s harus string".to_string()))?,
            )?;
            let iv = Self::parse_iv(o.get("__iv"))?;
            return self.w_str(&b, &iv, depth);
        }
        if let Some(a) = o.get("__a") {
            let s = a
                .as_str()
                .ok_or_else(|| RpgtlError::Marshal("__a harus string".to_string()))?;
            self.w_str_enc(s.as_bytes(), false);
            return Ok(());
        }
        if o.contains_key("__u") || o.contains_key("__re") {
            let is_u = o.contains_key("__u");
            let b64 = if is_u {
                o.get("b64").and_then(Value::as_str)
            } else {
                o.get("__re").and_then(Value::as_str)
            }
            .ok_or_else(|| RpgtlError::Marshal("data biner __u/__re tidak valid".to_string()))?;
            let b = b64_dec(b64)?;
            let iv = Self::parse_iv(o.get("__iv"))?;
            if !iv.is_empty() {
                self.w8(0x49);
            }
            if is_u {
                self.w8(0x75);
                let cls = o["__u"]
                    .as_str()
                    .ok_or_else(|| RpgtlError::Marshal("__u harus string".to_string()))?;
                self.w_sym(cls);
            } else {
                self.w8(0x2f);
            }
            self.w_long(b.len() as i64);
            self.w_raw(&b);
            if !is_u {
                let opts = o.get("o").and_then(Value::as_u64).unwrap_or(0) as u8;
                self.w8(opts);
            }
            if !iv.is_empty() {
                self.w_iv(&iv, depth)?;
            }
            self.n_obj += 1;
            return Ok(());
        }
        if let Some(u_cls) = o.get("__U") {
            self.w8(0x55);
            self.w_sym(
                u_cls
                    .as_str()
                    .ok_or_else(|| RpgtlError::Marshal("__U harus string".to_string()))?,
            );
            self.n_obj += 1;
            let val = o
                .get("v")
                .ok_or_else(|| RpgtlError::Marshal("__U tanpa field v".to_string()))?;
            return self.w(val, depth + 1);
        }
        if let Some(k) = o.get("__k") {
            let tag = k
                .as_str()
                .and_then(|s| s.bytes().next())
                .ok_or_else(|| RpgtlError::Marshal("__k tidak valid".to_string()))?;
            let n = o
                .get("n")
                .and_then(Value::as_str)
                .ok_or_else(|| RpgtlError::Marshal("__k tanpa nama".to_string()))?;
            self.n_obj += 1;
            self.w8(tag);
            self.w_long(n.len() as i64);
            self.w_raw(n.as_bytes());
            return Ok(());
        }
        if o.contains_key("__h") || o.contains_key("__hp") {
            let has_def = o.contains_key("__hd");
            self.n_obj += 1;
            self.w8(if has_def { 0x7d } else { 0x7b });
            if let Some(hp) = o.get("__hp") {
                let arr = hp
                    .as_array()
                    .ok_or_else(|| RpgtlError::Marshal("__hp harus array".to_string()))?;
                self.w_long(arr.len() as i64);
                for pair in arr {
                    let p = pair
                        .as_array()
                        .ok_or_else(|| RpgtlError::Marshal("elemen __hp harus pasangan".to_string()))?;
                    if p.len() != 2 {
                        return Err(RpgtlError::Marshal("elemen __hp harus panjang 2".to_string()));
                    }
                    self.w(&p[0], depth + 1)?;
                    self.w(&p[1], depth + 1)?;
                }
            } else {
                let htype = o["__h"].as_str().unwrap_or("s");
                if let Some(ord) = o.get("__ord").and_then(Value::as_array) {
                    let count = ord.iter().filter(|v| v.is_string()).count();
                    self.w_long(count as i64);
                    for kv in ord {
                        let Some(k) = kv.as_str() else {
                            continue;
                        };
                        if htype == "i" {
                            let kn = k.parse::<i64>().map_err(|_| {
                                RpgtlError::Marshal(format!("kunci hash int tidak valid: {k}"))
                            })?;
                            self.w_int(kn);
                        } else {
                            self.w_str_enc(k.as_bytes(), true);
                        }
                        let val = o.get(k).unwrap_or(&Value::Null);
                        self.w(val, depth + 1)?;
                    }
                } else {
                    let count = o.keys().filter(|k| !k.starts_with("__")).count();
                    self.w_long(count as i64);
                    for (k, val) in o.iter() {
                        if k.starts_with("__") {
                            continue;
                        }
                        if htype == "i" {
                            let kn = k.parse::<i64>().map_err(|_| {
                                RpgtlError::Marshal(format!("kunci hash int tidak valid: {k}"))
                            })?;
                            self.w_int(kn);
                        } else {
                            self.w_str_enc(k.as_bytes(), true);
                        }
                        self.w(val, depth + 1)?;
                    }
                }
            }
            if has_def {
                self.w(o.get("__hd").unwrap(), depth + 1)?;
            }
            return Ok(());
        }

        if o.len() == 3
            && o.contains_key("code")
            && o.contains_key("indent")
            && o.contains_key("parameters")
        {
            return self.w_ruby_object(o, "RPG::EventCommand", depth);
        }
        Err(RpgtlError::Marshal("objek tanpa kelas (__c)".to_string()))
    }

    #[inline]
    fn w_int(&mut self, i: i64) {
        if (-(1i64 << 30)..(1i64 << 30)).contains(&i) {
            self.w8(0x69);
            self.w_long(i);
        } else {
            self.w_big_val(&BigInt::from(i));
        }
    }

    fn w(&mut self, v: &Value, depth: usize) -> Result<(), RpgtlError> {
        if depth > MAX_DEPTH {
            return Err(RpgtlError::Marshal(
                "kedalaman Marshal melebihi batas".to_string(),
            ));
        }
        match v {
            Value::Null => {
                self.w8(0x30);
                Ok(())
            }
            Value::Bool(true) => {
                self.w8(0x54);
                Ok(())
            }
            Value::Bool(false) => {
                self.w8(0x46);
                Ok(())
            }
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    self.w_int(i);
                    Ok(())
                } else if let Some(u) = n.as_u64() {
                    self.w_big_val(&BigInt::from(u));
                    Ok(())
                } else {
                    Err(RpgtlError::Marshal(
                        "angka desimal harus berbentuk {__f}".to_string(),
                    ))
                }
            }
            Value::String(s) => {
                self.w_str_enc(s.as_bytes(), true);
                Ok(())
            }
            Value::Array(arr) => {
                self.n_obj += 1;
                self.w8(0x5b);
                self.w_long(arr.len() as i64);
                for item in arr {
                    self.w(item, depth + 1)?;
                }
                Ok(())
            }
            Value::Object(o) => self.w_obj(o, depth),
        }
    }
}

pub fn view_to_marshal(root: &Value) -> Result<Vec<u8>, RpgtlError> {
    let mut w = Writer {
        buf: Vec::with_capacity(4096),
        n_obj: 0,
        sym_tab: HashMap::new(),
        float_idx: HashMap::new(),
    };
    w.w8(4);
    w.w8(8);
    w.w(root, 0)?;
    Ok(w.buf)
}
