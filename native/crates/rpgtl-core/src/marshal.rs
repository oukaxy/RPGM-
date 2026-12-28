use std::collections::HashMap;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use num_bigint::{BigInt, Sign};
use serde_json::{json, Map, Number, Value};

use crate::error::RpgtlError;

const MAX_DEPTH: usize = 64;

fn is_ascii(b: &[u8]) -> bool {
    b.iter().all(|&x| x <= 127)
}

fn b64_enc(b: &[u8]) -> String {
    B64.encode(b)
}

fn b64_dec(s: &str) -> Result<Vec<u8>, RpgtlError> {
    B64.decode(s)
        .map_err(|e| RpgtlError::Marshal(format!("base64 tidak valid: {e}")))
}

enum Inner {
    Str { bytes: Vec<u8>, idx: usize },
    UserDef { cls: String, bytes: Vec<u8> },
    Regexp { src: Vec<u8>, opts: u8 },
    Val { val: Value, idx: Option<usize> },
}

struct Reader<'a> {
    u8s: &'a [u8],
    p: usize,
    syms: Vec<String>,
    objs: Vec<Option<Value>>,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8, RpgtlError> {
        if self.p >= self.u8s.len() {
            return Err(RpgtlError::Marshal("data terpotong".to_string()));
        }
        let b = self.u8s[self.p];
        self.p += 1;
        Ok(b)
    }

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
        if c > 0 {
            Ok(v)
        } else if n == 8 {
            Ok(v)
        } else {
            Ok(v - (1i64 << (8 * n)))
        }
    }

    fn len_usize(&mut self) -> Result<usize, RpgtlError> {
        let v = self.long()?;
        usize::try_from(v).map_err(|_| RpgtlError::Marshal("panjang negatif".to_string()))
    }

    fn bytes(&mut self) -> Result<Vec<u8>, RpgtlError> {
        let n = self.len_usize()?;
        Ok(self.raw(n)?.to_vec())
    }

    fn sym_name(&mut self, depth: usize) -> Result<String, RpgtlError> {
        if depth > MAX_DEPTH {
            return Err(RpgtlError::Marshal("kedalaman Marshal melebihi batas".to_string()));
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
        let b = self.bytes()?;
        let name = String::from_utf8_lossy(&b).into_owned();
        self.syms.push(name.clone());
        if iv {
            let n = self.len_usize()?;
            for _ in 0..n {
                let _ = self.sym_name(depth + 1)?;
                let _ = self.read(depth + 1)?;
            }
        }
        Ok(name)
    }

    fn str_view(b: &[u8], iv: &[(String, Value)]) -> Value {
        if iv.len() == 1 && iv[0].0 == "E" {
            if iv[0].1 == Value::Bool(true) {
                if let Ok(s) = std::str::from_utf8(b) {
                    return Value::String(s.to_string());
                }
            } else if iv[0].1 == Value::Bool(false) && is_ascii(b) {
                let ascii: String = b.iter().map(|&c| c as char).collect();
                let mut m = Map::new();
                m.insert("__a".to_string(), Value::String(ascii));
                return Value::Object(m);
            }
        }
        let mut m = Map::new();
        m.insert("__s".to_string(), Value::String(b64_enc(b)));
        if !iv.is_empty() {
            let iv_arr = iv
                .iter()
                .map(|(k, v)| json!([k, v]))
                .collect::<Vec<Value>>();
            m.insert("__iv".to_string(), Value::Array(iv_arr));
        }
        Value::Object(m)
    }

    fn hash_view(pairs: Vec<(Value, Value)>, def: Option<Value>) -> Value {
        let mut m = Map::new();
        let all_int = pairs.iter().all(|(k, _)| k.is_i64() || k.is_u64());
        let all_safe_str = pairs
            .iter()
            .all(|(k, _)| k.as_str().is_some_and(|s| !s.starts_with("__")));

        if all_int {
            m.insert("__h".to_string(), Value::String("i".to_string()));
            let want: Vec<String> = pairs
                .iter()
                .map(|(k, _)| k.as_i64().map(|n| n.to_string()).unwrap_or_else(|| k.to_string()))
                .collect();
            for (k, v) in pairs {
                let ks = k.as_i64().map(|n| n.to_string()).unwrap_or_else(|| k.to_string());
                m.insert(ks, v);
            }
            // Match JS Object.keys order: non-negative array indices sorted ascending first.
            let mut got: Vec<String> = m
                .keys()
                .filter(|k| !k.starts_with("__"))
                .cloned()
                .collect();
            got.sort_by(|a, b| match (a.parse::<u32>(), b.parse::<u32>()) {
                (Ok(x), Ok(y)) => x.cmp(&y),
                (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                (Err(_), Err(_)) => std::cmp::Ordering::Equal,
            });
            if want != got {
                m.insert("__ord".to_string(), json!(want));
            }
        } else if all_safe_str {
            m.insert("__h".to_string(), Value::String("s".to_string()));
            let want: Vec<String> = pairs
                .iter()
                .map(|(k, _)| k.as_str().unwrap().to_string())
                .collect();
            for (k, v) in pairs {
                m.insert(k.as_str().unwrap().to_string(), v);
            }
            let got: Vec<String> = m
                .keys()
                .filter(|k| !k.starts_with("__"))
                .cloned()
                .collect();
            if want != got {
                m.insert("__ord".to_string(), json!(want));
            }
        } else {
            let hp = pairs
                .into_iter()
                .map(|(k, v)| Value::Array(vec![k, v]))
                .collect();
            m.insert("__hp".to_string(), Value::Array(hp));
        }

        if let Some(d) = def {
            m.insert("__hd".to_string(), d);
        }
        Value::Object(m)
    }

    fn body(&mut self, t: u8, ivp: bool, depth: usize) -> Result<Inner, RpgtlError> {
        match t {
            0x22 => {
                let b = self.bytes()?;
                if ivp {
                    let idx = self.objs.len();
                    self.objs.push(None);
                    Ok(Inner::Str { bytes: b, idx })
                } else {
                    let v = json!({ "__s": b64_enc(&b) });
                    let idx = self.objs.len();
                    self.objs.push(Some(v.clone()));
                    Ok(Inner::Val {
                        val: v,
                        idx: Some(idx),
                    })
                }
            }
            0x66 => {
                let b = self.bytes()?;
                let v = json!({ "__f": String::from_utf8_lossy(&b).into_owned() });
                let idx = self.objs.len();
                self.objs.push(Some(v.clone()));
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
                let v = json!({ "__big": big.to_string() });
                let idx = self.objs.len();
                self.objs.push(Some(v.clone()));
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
                let v = Value::Array(a);
                self.objs[idx] = Some(v.clone());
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
                self.objs[idx] = Some(v.clone());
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
                let mut o = Map::new();
                o.insert("__c".to_string(), Value::String(cls));
                for _ in 0..n {
                    let k = self.sym_name(depth + 1)?;
                    let field = if let Some(s) = k.strip_prefix('@') {
                        s.to_string()
                    } else {
                        format!("~{k}")
                    };
                    o.insert(field, self.read(depth + 1)?);
                }
                let v = Value::Object(o);
                self.objs[idx] = Some(v.clone());
                Ok(Inner::Val {
                    val: v,
                    idx: Some(idx),
                })
            }
            0x75 => {
                let cls = self.sym_name(depth + 1)?;
                let b = self.bytes()?;
                if ivp {
                    Ok(Inner::UserDef { cls, bytes: b })
                } else {
                    let v = json!({ "__u": cls, "b64": b64_enc(&b) });
                    let idx = self.objs.len();
                    self.objs.push(Some(v.clone()));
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
                let v = json!({ "__U": cls, "v": val });
                self.objs[idx] = Some(v.clone());
                Ok(Inner::Val {
                    val: v,
                    idx: Some(idx),
                })
            }
            0x63 | 0x6d | 0x4d => {
                let b = self.bytes()?;
                let v = json!({ "__k": (t as char).to_string(), "n": String::from_utf8_lossy(&b).into_owned() });
                let idx = self.objs.len();
                self.objs.push(Some(v.clone()));
                Ok(Inner::Val {
                    val: v,
                    idx: Some(idx),
                })
            }
            0x2f => {
                let src = self.bytes()?;
                let opts = self.byte()?;
                if ivp {
                    Ok(Inner::Regexp { src, opts })
                } else {
                    let v = json!({ "__re": b64_enc(&src), "o": opts });
                    let idx = self.objs.len();
                    self.objs.push(Some(v.clone()));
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

    fn finish(&mut self, inner: Inner, iv: Vec<(String, Value)>) -> Result<Value, RpgtlError> {
        match inner {
            Inner::Str { bytes, idx } => {
                let v = Self::str_view(&bytes, &iv);
                self.objs[idx] = Some(v.clone());
                Ok(v)
            }
            Inner::UserDef { cls, bytes } => {
                let mut m = Map::new();
                m.insert("__u".to_string(), Value::String(cls));
                m.insert("b64".to_string(), Value::String(b64_enc(&bytes)));
                if !iv.is_empty() {
                    m.insert(
                        "__iv".to_string(),
                        Value::Array(iv.into_iter().map(|(k, v)| json!([k, v])).collect()),
                    );
                }
                let v = Value::Object(m);
                self.objs.push(Some(v.clone()));
                Ok(v)
            }
            Inner::Regexp { src, opts } => {
                let mut m = Map::new();
                m.insert("__re".to_string(), Value::String(b64_enc(&src)));
                m.insert("o".to_string(), Value::Number(Number::from(opts)));
                if !iv.is_empty() {
                    m.insert(
                        "__iv".to_string(),
                        Value::Array(iv.into_iter().map(|(k, v)| json!([k, v])).collect()),
                    );
                }
                let v = Value::Object(m);
                self.objs.push(Some(v.clone()));
                Ok(v)
            }
            Inner::Val { mut val, idx } => {
                if !iv.is_empty() {
                    if let Value::Object(ref mut o) = val {
                        o.insert(
                            "__iv".to_string(),
                            Value::Array(iv.into_iter().map(|(k, v)| json!([k, v])).collect()),
                        );
                        if let Some(i) = idx {
                            self.objs[i] = Some(val.clone());
                        }
                    } else {
                        return Err(RpgtlError::Marshal(
                            "ivar pada tipe ini belum didukung".to_string(),
                        ));
                    }
                }
                Ok(val)
            }
        }
    }

    fn read(&mut self, depth: usize) -> Result<Value, RpgtlError> {
        if depth > MAX_DEPTH {
            return Err(RpgtlError::Marshal("kedalaman Marshal melebihi batas".to_string()));
        }
        let t = self.byte()?;
        match t {
            0x30 => Ok(Value::Null),
            0x54 => Ok(Value::Bool(true)),
            0x46 => Ok(Value::Bool(false)),
            0x69 => Ok(Value::Number(Number::from(self.long()?))),
            0x3a | 0x3b => {
                self.p -= 1;
                let s = self.sym_name(depth + 1)?;
                Ok(json!({ "__y": s }))
            }
            0x40 => {
                let i = self.len_usize()?;
                self.objs
                    .get(i)
                    .and_then(|o| o.clone())
                    .ok_or_else(|| RpgtlError::Marshal("tautan objek tidak valid".to_string()))
            }
            0x49 => {
                if self.p < self.u8s.len() && self.u8s[self.p] == 0x3a {
                    self.p -= 1;
                    let s = self.sym_name(depth + 1)?;
                    return Ok(json!({ "__y": s }));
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
    r.read(0)
}

fn is_flonum(text: &str) -> bool {
    let low = text.to_lowercase();
    if low.contains("inf") || low.contains("nan") {
        return false;
    }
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
    fn w8(&mut self, b: u8) {
        self.buf.push(b);
    }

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
        let mut tmp = Vec::with_capacity(4);
        let mut v = x;
        for i in 1..=4i8 {
            tmp.push((v.rem_euclid(256)) as u8);
            v = v.div_euclid(256);
            if v == 0 {
                self.w8(i as u8);
                break;
            }
            if v == -1 {
                self.w8((-i) as u8);
                break;
            }
        }
        self.w_raw(&tmp);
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

    fn w_iv(&mut self, iv: &[(String, Value)], depth: usize) -> Result<(), RpgtlError> {
        self.w_long(iv.len() as i64);
        for (k, v) in iv {
            self.w_sym(k);
            self.w(v, depth + 1)?;
        }
        Ok(())
    }

    fn parse_iv(v: Option<&Value>) -> Result<Vec<(String, Value)>, RpgtlError> {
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
                .ok_or_else(|| RpgtlError::Marshal("kunci __iv harus string".to_string()))?
                .to_string();
            out.push((k, pair[1].clone()));
        }
        Ok(out)
    }

    fn w_str(&mut self, b: &[u8], iv: &[(String, Value)], depth: usize) -> Result<(), RpgtlError> {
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

    fn w_big(&mut self, text: &str) -> Result<(), RpgtlError> {
        let big: BigInt = text
            .parse()
            .map_err(|_| RpgtlError::Marshal(format!("bignum tidak valid: {text}")))?;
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
        Ok(())
    }

    fn w_obj(&mut self, o: &Map<String, Value>, depth: usize) -> Result<(), RpgtlError> {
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
            let b: Vec<u8> = s.chars().map(|c| c as u8).collect();
            return self.w_str(&b, &[("E".to_string(), Value::Bool(false))], depth);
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
                let keys: Vec<String> = if let Some(ord) = o.get("__ord").and_then(Value::as_array) {
                    ord.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                } else {
                    o.keys()
                        .filter(|k| !k.starts_with("__"))
                        .cloned()
                        .collect()
                };
                self.w_long(keys.len() as i64);
                for k in keys {
                    if htype == "i" {
                        let kn = k
                            .parse::<i64>()
                            .map_err(|_| RpgtlError::Marshal(format!("kunci hash int tidak valid: {k}")))?;
                        self.w(&Value::Number(Number::from(kn)), depth + 1)?;
                    } else {
                        self.w(&Value::String(k.clone()), depth + 1)?;
                    }
                    let val = o.get(&k).unwrap_or(&Value::Null);
                    self.w(val, depth + 1)?;
                }
            }
            if has_def {
                self.w(o.get("__hd").unwrap(), depth + 1)?;
            }
            return Ok(());
        }

        let keys: Vec<String> = o.keys().filter(|k| *k != "__c").cloned().collect();
        let cls = if let Some(c) = o.get("__c").and_then(Value::as_str) {
            c.to_string()
        } else {
            let mut sorted = keys.clone();
            sorted.sort();
            if sorted == ["code", "indent", "parameters"] {
                "RPG::EventCommand".to_string()
            } else {
                return Err(RpgtlError::Marshal("objek tanpa kelas (__c)".to_string()));
            }
        };
        if o.contains_key("__iv") {
            return Err(RpgtlError::Marshal(
                "ivar pada objek belum didukung".to_string(),
            ));
        }
        self.n_obj += 1;
        self.w8(0x6f);
        self.w_sym(&cls);
        self.w_long(keys.len() as i64);
        for k in keys {
            let sym = if let Some(s) = k.strip_prefix('~') {
                s.to_string()
            } else {
                format!("@{k}")
            };
            self.w_sym(&sym);
            self.w(&o[&k], depth + 1)?;
        }
        Ok(())
    }

    fn w(&mut self, v: &Value, depth: usize) -> Result<(), RpgtlError> {
        if depth > MAX_DEPTH {
            return Err(RpgtlError::Marshal("kedalaman Marshal melebihi batas".to_string()));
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
                    if (-(1i64 << 30)..(1i64 << 30)).contains(&i) {
                        self.w8(0x69);
                        self.w_long(i);
                        Ok(())
                    } else {
                        self.w_big(&i.to_string())
                    }
                } else if let Some(u) = n.as_u64() {
                    self.w_big(&u.to_string())
                } else {
                    Err(RpgtlError::Marshal(
                        "angka desimal harus berbentuk {__f}".to_string(),
                    ))
                }
            }
            Value::String(s) => {
                self.w_str(s.as_bytes(), &[("E".to_string(), Value::Bool(true))], depth)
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
