//! Paint.NET's own file format, `.pdn`, as versions 3 to 5 write it:
//!
//! `PDN3`, a 3-byte length, a little XML header (size, thumbnail), and then the picture as
//! .NET's BinaryFormatter saves any program's objects (Microsoft's public MS-NRBF). Two forms:
//! `00 01`, where the pixels follow after the objects in packed pieces, and the older one where
//! objects and pixels are all inside one gzip stream.

pub mod nrbf;
mod read;
mod write;

pub use read::read;
pub(crate) use read::unbase64;
pub(crate) use write::base64;
pub use write::write;

/// For checking against real files: the objects of `data` as they are, and as this program
/// would write them for the same picture under the same version. `None` for other layouts.
pub fn rewritten(data: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let at = 7 + u32::from_le_bytes([data[4], data[5], data[6], 0]) as usize;
    if data.get(at..at + 2) != Some(&[0, 1]) {
        return None;
    }
    let mut r = nrbf::Reader::new(data, at + 2);
    let g = r.read().ok()?;
    let root = nrbf::Value::Ref(g.root);
    let saved = g.member(&root, "savedWith").ok()?;
    let v = |n: &str| g.int(saved, n).ok().map(|v| v as i32);
    let list = g.member(&root, "layers").ok()?;
    let room = g.array(g.member(list, "_items").ok()?).ok()?.len() as i32;
    let changes = g.int(list, "_version").ok()? as i32;
    let doc = read(data).ok()?;
    let again = write::objects(&doc, [v("_Major")?, v("_Minor")?, v("_Build")?, v("_Revision")?], Some((room, changes)));
    Some((data[at + 2..r.at].to_vec(), again))
}
