//! Reads what .NET's BinaryFormatter wrote (MS-NRBF), as plain data: names and values.
//! Nothing named in a file is ever run or created; that is what makes the format risky in .NET.

use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Arc<str>),
    /// Another object, by number.
    Ref(i32),
}

#[derive(Debug)]
pub enum Object {
    Class { name: Arc<str>, members: Vec<(Arc<str>, Value)> },
    Array(Vec<Value>),
    Bytes(Vec<u8>),
    Str(Arc<str>),
}

pub type Result<T> = std::result::Result<T, String>;

pub struct Graph {
    pub root: i32,
    pub objects: HashMap<i32, Object>,
}

impl Graph {
    pub fn object(&self, v: &Value) -> Result<&Object> {
        match v {
            Value::Ref(id) => self.objects.get(id).ok_or_else(|| format!("object {id} is missing")),
            v => Err(format!("expected an object, found {v:?}")),
        }
    }

    pub fn class(&self, v: &Value) -> Result<(&str, &[(Arc<str>, Value)])> {
        match self.object(v)? {
            Object::Class { name, members } => Ok((name, members)),
            o => Err(format!("expected a class, found {}", o.kind())),
        }
    }

    /// A member by name. Inherited ones are called `Base+name`; either way finds them.
    pub fn member<'a>(&'a self, v: &Value, name: &str) -> Result<&'a Value> {
        let (class, members) = self.class(v)?;
        members
            .iter()
            .find(|(n, _)| &**n == name)
            .or_else(|| members.iter().find(|(n, _)| n.rsplit('+').next() == Some(name)))
            .map(|(_, v)| v)
            .ok_or_else(|| format!("{class} has no {name}"))
    }

    pub fn int(&self, v: &Value, name: &str) -> Result<i64> {
        match self.member(v, name)? {
            Value::Int(i) => Ok(*i),
            o => Err(format!("{name} is {o:?}, not a number")),
        }
    }

    pub fn bool(&self, v: &Value, name: &str) -> Result<bool> {
        match self.member(v, name)? {
            Value::Bool(b) => Ok(*b),
            o => Err(format!("{name} is {o:?}, not yes or no")),
        }
    }

    pub fn string(&self, v: &Value) -> Result<Arc<str>> {
        match v {
            Value::Str(s) => Ok(s.clone()),
            v => match self.object(v)? {
                Object::Str(s) => Ok(s.clone()),
                o => Err(format!("expected text, found {}", o.kind())),
            },
        }
    }

    pub fn array(&self, v: &Value) -> Result<&[Value]> {
        match self.object(v)? {
            Object::Array(a) => Ok(a),
            o => Err(format!("expected a list, found {}", o.kind())),
        }
    }
}

impl Object {
    fn kind(&self) -> String {
        match self {
            Object::Class { name, .. } => name.to_string(),
            Object::Array(a) => format!("a list of {}", a.len()),
            Object::Bytes(b) => format!("{} bytes", b.len()),
            Object::Str(s) => format!("{s:?}"),
        }
    }
}

/// What kind of value a class says each of its members is.
#[derive(Clone, Debug)]
enum Kind {
    Primitive(u8),
    /// Comes as a record of its own.
    Record,
}

#[derive(Debug)]
struct Shape {
    name: Arc<str>,
    members: Vec<Arc<str>>,
    kinds: Vec<Kind>,
}

pub struct Reader<'a> {
    data: &'a [u8],
    pub at: usize,
    objects: HashMap<i32, Object>,
    shapes: HashMap<i32, Arc<Shape>>,
    depth: u32,
}

/// Objects inside objects this deep are not a picture.
const DEEPEST: u32 = 200;

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8], at: usize) -> Reader<'a> {
        Reader { data, at, objects: HashMap::new(), shapes: HashMap::new(), depth: 0 }
    }

    /// Reads to the end-of-message mark; `at` is then just after it.
    pub fn read(&mut self) -> Result<Graph> {
        if self.u8()? != 0 {
            return Err("doesn't start like a BinaryFormatter stream".into());
        }
        let root = self.i32()?;
        self.take(12)?;
        loop {
            let t = self.u8()?;
            match t {
                11 => break,
                12 => self.library()?,
                t => {
                    self.record(t)?;
                }
            }
        }
        Ok(Graph { root, objects: std::mem::take(&mut self.objects) })
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let s = self.at.checked_add(n).and_then(|end| self.data.get(self.at..end)).ok_or("the file ends too early")?;
        self.at += n;
        Ok(s)
    }
    fn arr<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("asked for N"))
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.arr()?))
    }
    /// A count can't be more than the bytes left could hold: no file can ask for terabytes.
    fn count(&mut self) -> Result<usize> {
        let n = self.i32()?;
        if n < 0 || n as usize > self.data.len() - self.at {
            return Err(format!("impossible count {n}"));
        }
        Ok(n as usize)
    }
    fn string(&mut self) -> Result<Arc<str>> {
        let mut n = 0usize;
        for shift in (0..35).step_by(7) {
            let b = self.u8()?;
            n |= ((b & 127) as usize) << shift;
            if b < 128 {
                let s = std::str::from_utf8(self.take(n)?).map_err(|_| "text that isn't UTF-8")?;
                return Ok(s.into());
            }
        }
        Err("impossible text length".into())
    }

    fn library(&mut self) -> Result<()> {
        self.i32()?;
        self.string()?;
        Ok(())
    }

    fn primitive(&mut self, kind: u8) -> Result<Value> {
        Ok(match kind {
            1 => Value::Bool(self.u8()? != 0),
            2 => Value::Int(self.u8()? as i64),
            3 => {
                // One character, 1 to 4 bytes of UTF-8.
                let b = self.u8()?;
                self.take(match b { 0..=0x7f => 0, 0xc0..=0xdf => 1, 0xe0..=0xef => 2, _ => 3 })?;
                Value::Int(b as i64)
            }
            5 => Value::Str(self.string()?),
            6 => Value::Float(f64::from_le_bytes(self.arr()?)),
            7 => Value::Int(i16::from_le_bytes(self.arr()?) as i64),
            8 => Value::Int(self.i32()? as i64),
            9 | 12 | 13 => Value::Int(i64::from_le_bytes(self.arr()?)),
            10 => Value::Int(self.u8()? as i8 as i64),
            11 => Value::Float(f32::from_le_bytes(self.arr()?) as f64),
            14 => Value::Int(u16::from_le_bytes(self.arr()?) as i64),
            15 => Value::Int(u32::from_le_bytes(self.arr()?) as i64),
            16 => Value::Int(u64::from_le_bytes(self.arr()?) as i64),
            17 => Value::Null,
            18 => Value::Str(self.string()?),
            k => return Err(format!("unknown kind of value {k}")),
        })
    }

    fn kinds(&mut self, n: usize) -> Result<Vec<Kind>> {
        let tags = self.take(n)?.to_vec();
        tags.into_iter().map(|t| self.kind(t)).collect()
    }

    fn kind(&mut self, tag: u8) -> Result<Kind> {
        match tag {
            0 => return Ok(Kind::Primitive(self.u8()?)),
            1 | 2 | 5 | 6 => {}
            3 => drop(self.string()?),
            4 => {
                self.string()?;
                self.i32()?;
            }
            7 => drop(self.u8()?),
            t => return Err(format!("unknown member type {t}")),
        }
        Ok(Kind::Record)
    }

    fn record(&mut self, tag: u8) -> Result<Value> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err("objects nested too deep".into());
        }
        let v = self.record_inner(tag);
        self.depth -= 1;
        v
    }

    fn record_inner(&mut self, tag: u8) -> Result<Value> {
        match tag {
            1 => {
                let id = self.i32()?;
                let like = self.i32()?;
                let shape = self.shapes.get(&like).cloned().ok_or("a class like one that never came")?;
                self.class(id, shape)
            }
            2..=5 => {
                let id = self.i32()?;
                let name = self.string()?;
                let n = self.count()?;
                let members = (0..n).map(|_| self.string()).collect::<Result<Vec<_>>>()?;
                // 2 and 3 leave the types out; then every member is a record.
                let kinds = if tag >= 4 { self.kinds(n)? } else { vec![Kind::Record; n] };
                if tag == 3 || tag == 5 {
                    self.i32()?;
                }
                self.class(id, Arc::new(Shape { name, members, kinds }))
            }
            6 => {
                let id = self.i32()?;
                let s = self.string()?;
                self.objects.insert(id, Object::Str(s.clone()));
                Ok(Value::Str(s))
            }
            7 => {
                let id = self.i32()?;
                let form = self.u8()?;
                let rank = self.count()?;
                let lengths = (0..rank).map(|_| self.count()).collect::<Result<Vec<_>>>()?;
                if form >= 3 {
                    self.take(4 * rank)?;
                }
                let tag = self.u8()?;
                let kind = self.kind(tag)?;
                let n = lengths.iter().try_fold(1usize, |a, b| a.checked_mul(*b)).ok_or("impossible list size")?;
                let v = self.values(n, &kind)?;
                self.objects.insert(id, Object::Array(v));
                Ok(Value::Ref(id))
            }
            8 => {
                let k = self.u8()?;
                self.primitive(k)
            }
            9 => Ok(Value::Ref(self.i32()?)),
            10 => Ok(Value::Null),
            15 => {
                let id = self.i32()?;
                let n = self.count()?;
                let k = self.u8()?;
                let o = if k == 2 {
                    Object::Bytes(self.take(n)?.to_vec())
                } else {
                    Object::Array((0..n).map(|_| self.primitive(k)).collect::<Result<_>>()?)
                };
                self.objects.insert(id, o);
                Ok(Value::Ref(id))
            }
            16 | 17 => {
                let id = self.i32()?;
                let n = self.count()?;
                let v = self.values(n, &Kind::Record)?;
                self.objects.insert(id, Object::Array(v));
                Ok(Value::Ref(id))
            }
            t => Err(format!("unknown record {t}")),
        }
    }

    fn class(&mut self, id: i32, shape: Arc<Shape>) -> Result<Value> {
        self.shapes.insert(id, shape.clone());
        let mut members = Vec::with_capacity(shape.members.len());
        for (name, kind) in shape.members.iter().zip(&shape.kinds) {
            let v = match kind {
                Kind::Primitive(k) => self.primitive(*k)?,
                Kind::Record => self.next()?,
            };
            members.push((name.clone(), v));
        }
        self.objects.insert(id, Object::Class { name: shape.name.clone(), members });
        Ok(Value::Ref(id))
    }

    /// The next record that is a value: libraries may be named anywhere in between.
    fn next(&mut self) -> Result<Value> {
        loop {
            match self.u8()? {
                12 => self.library()?,
                t => return self.record(t),
            }
        }
    }

    fn values(&mut self, n: usize, kind: &Kind) -> Result<Vec<Value>> {
        let mut out = vec![];
        while out.len() < n {
            if let Kind::Primitive(k) = kind {
                out.push(self.primitive(*k)?);
                continue;
            }
            // A run of empty places is written as one record.
            let run = match self.u8()? {
                12 => {
                    self.library()?;
                    continue;
                }
                13 => self.u8()? as usize,
                14 => self.count()?,
                t => {
                    out.push(self.record(t)?);
                    continue;
                }
            };
            if run > n - out.len() {
                return Err("more empty places than the list has".into());
            }
            out.extend(std::iter::repeat_n(Value::Null, run));
        }
        Ok(out)
    }
}
