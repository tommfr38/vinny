//! ExpressionManager's requests, made with Discord's own http client: an emoji or sticker of a
//! server created, renamed or deleted, and a sticker looked up. One call, one request: nothing here
//! tries again. Discord signs them; Vinny never sees the token, and logs neither address nor reply.
//!
//! Stable 2.0.102170 (`vault/Research/ExpressionManager.md`). All but one go through the request
//! struct of `friend_invites.rs`, with a body: a `serde_json::Value` of Discord's, made with
//! Discord's functions, which the future only borrows. A new sticker is a form with a file:
//! [`UPLOAD`] makes that request, and what it returns is a box around the same kind of future.

#![allow(unsafe_op_in_unsafe_fn)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Wake, Waker};

use vinny::core::HttpMethod;
use vinny_hook::inline::safe_read;

use crate::friend_invites::{in_runtime, options, request, Boxed, CLIENT_HTTP, DONE, DROP_OPTIONS, DROP_RESPONSE, PENDING, SEND};
use crate::message_row::f;

type Range = (u64, u64, u64);

/// `(http, server, &Upload) -> future`: `POST /guilds/{server}/stickers`. Takes the `Upload` over.
const UPLOAD: Range = (0xcfb8758, 0xcfb8bc8, 0xa6320e3fc4112477);
/// Boxes what [`UPLOAD`] returns: `[future, its table, what makes a sticker of the reply]`.
const BOXES: Range = (0xce70384, 0xce703f4, 0xf9f3ce8d9e709e99);
/// The poll of the future in that box. Its output is [`SEND`]'s.
const UPLOAD_POLL: Range = (0xcf74fec, 0xcf753b0, 0x5e34d591538793cf);
/// serde_json: `() -> Map` (x8), `(&mut map, &key, &value) -> what was there` (x8), `(&&str) -> Value` (x8), and a Value's drop.
const MAP: Range = (0xd495310, 0xd49533c, 0x8c5a9e9c68249a95);
const INSERT: Range = (0xe9e15f0, 0xe9e1670, 0xa38785eeb81d69e1);
const TEXT: Range = (0x882f1e8, 0x882f2a4, 0x17346056c6c3cfd5);
const DROP_VALUE: Range = (0xce99318, 0xce99358, 0xf4003fad525cc448);
/// `(&error) -> &str`: the `message` of the JSON Discord refused with; 0 if it has none.
const MESSAGE: Range = (0xcfcc85c, 0xcfcc8ac, 0x151fd06ebeec0f64);
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
/// Relied on: Discord renaming an emoji, whose request is laid out as Vinny's.
const RENAME: Range = (0xcfb84c4, 0xcfb8758, 0xc35e4d7b6218bdf5);
const USED: [Range; 13] = [UPLOAD, BOXES, UPLOAD_POLL, MAP, INSERT, TEXT, DROP_VALUE, MESSAGE, ALLOC, RENAME, SEND, DROP_RESPONSE, DROP_OPTIONS];

static READY: AtomicBool = AtomicBool::new(false);

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::friend_invites::found() { return Err("Discord's requests can't be made".into()); }
    crate::message_row::prepare(m, slide, &USED)?;
    READY.store(true, Ordering::Release);
    Ok(())
}
pub(crate) fn ready() -> bool { READY.load(Ordering::Acquire) }

/// serde_json's `Value`; an object is its `Map`, in place.
#[repr(C)] struct Value([u64; 9]);
/// What `insert` found under the key: nothing, for a new one.
#[repr(C)] struct Was([u64; 10]);
type Text = [u64; 3];

/// A `String` in Discord's memory. An empty one has none.
unsafe fn string(bytes: &[u8]) -> Option<Text> {
    if bytes.is_empty() { return Some([0, 1, 0]); }
    let at = f::<unsafe extern "C-unwind" fn(usize, usize) -> *mut u8>(ALLOC)(bytes.len(), 1);
    if at.is_null() { return None; }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
    Some([bytes.len() as u64, at as u64, bytes.len() as u64])
}

/// serde_json's tags in the first word of a [`Value`]; an object has its map there. A number is
/// `[tag, 0, n]` if it is a whole one from 0 up, an array `[tag, capacity, pointer, length]`.
const NUMBER: u64 = 1 << 63 | 2;
const ARRAY: u64 = 1 << 63 | 4;

/// `v` in Discord's memory. None for what no request of Vinny's has (null, bool, other numbers).
unsafe fn value(v: &serde_json::Value) -> Option<Value> {
    use serde_json::Value as Json;
    match v {
        Json::Number(n) => Some(Value([NUMBER, 0, n.as_u64()?, 0, 0, 0, 0, 0, 0])),
        Json::String(s) => Some(f::<unsafe extern "C-unwind" fn(*const [u64; 2]) -> Value>(TEXT)(&[s.as_ptr() as u64, s.len() as u64])),
        Json::Array(list) if list.is_empty() => Some(Value([ARRAY, 0, 8, 0, 0, 0, 0, 0, 0])),
        Json::Array(list) => {
            let at = f::<unsafe extern "C-unwind" fn(usize, usize) -> *mut Value>(ALLOC)(list.len() * size_of::<Value>(), 8);
            if at.is_null() { return None; }
            let mut made = Value([ARRAY, list.len() as u64, at as u64, 0, 0, 0, 0, 0, 0]);
            for (i, v) in list.iter().enumerate() {
                let Some(v) = value(v) else { drop_value(&mut made); return None };
                at.add(i).write(v);
                made.0[3] += 1;
            }
            Some(made)
        }
        Json::Object(fields) => {
            let mut map = f::<unsafe extern "C-unwind" fn() -> Value>(MAP)();
            for (key, v) in fields {
                let Some((key, v)) = string(key.as_bytes()).zip(value(v)) else { drop_value(&mut map); return None };
                // The key and the value are moved in.
                let _: Was = f::<unsafe extern "C-unwind" fn(*mut Value, *const Text, *const Value) -> Was>(INSERT)(&mut map, &key, &v);
            }
            Some(map)
        }
        _ => None,
    }
}

unsafe fn drop_value(v: &mut Value) { f::<unsafe extern "C-unwind" fn(*mut Value)>(DROP_VALUE)(v) }

/// The reply's text, or what Discord said when it refused (empty: nothing, or it wasn't reached).
pub(crate) type Reply = Result<String, String>;
type Then = Box<dyn FnOnce(Reply) + Send>;
/// `_path`, `options` and `body` are borrowed by the future until it is dropped.
struct Running { future: Boxed, _path: String, options: Option<Box<[u64; 88]>>, body: Option<Box<Value>>, client: u64, then: Then }
// Only touched on the main queue.
unsafe impl Send for Running {}
struct Job(Mutex<Option<Running>>);

impl Wake for Job {
    fn wake(self: Arc<Self>) { crate::send_wait::on_main(Box::new(move || poll(self))); }
}

fn poll(job: Arc<Job>) {
    let Ok(mut slot) = job.0.lock() else { return };
    let Some(running) = slot.as_ref() else { return };
    let waker = Waker::from(job.clone());
    // SAFETY: a future of Discord's, polled as its table says, never after it ended.
    let Some(mut out) = in_runtime(|| unsafe { ((*running.future.vtable).poll)(running.future.data, &mut Context::from_waker(&waker)) }) else { return };
    if out[0] == PENDING { return; }
    let Some(mut done) = slot.take() else { return };
    drop(slot);
    let reply = if out[0] == DONE {
        let (at, len) = (out[8], out[9] as usize);
        Ok((len < 1 << 22).then(|| safe_read(at, len)).flatten().and_then(|b| String::from_utf8(b).ok()).unwrap_or_default())
    } else {
        // shortcut: the error stays allocated, as in `friend_invites.rs`: its drop isn't proven.
        // SAFETY: by its hash; it only looks into the error.
        let [at, len] = unsafe { f::<unsafe extern "C-unwind" fn(*const u64) -> [u64; 2]>(MESSAGE)(out.as_ptr()) };
        Err(if at == 0 || len > 1 << 12 { None } else { safe_read(at, len as usize) }.and_then(|b| String::from_utf8(b).ok()).unwrap_or_default())
    };
    // SAFETY: the future has ended; it, the response and what it borrowed are dropped once each,
    // inside the runtime as it ran.
    in_runtime(|| unsafe {
        if reply.is_ok() { f::<unsafe extern "C-unwind" fn(*mut u64)>(DROP_RESPONSE)(out[1..].as_mut_ptr()); }
        let table = &*done.future.vtable;
        if let Some(drop) = table.drop { drop(done.future.data); }
        if table.size > 0 { crate::commands::free(done.future.data); }
        if let Some(o) = &mut done.options { f::<unsafe extern "C-unwind" fn(*mut u64)>(DROP_OPTIONS)(o.as_mut_ptr()); }
        if let Some(b) = &mut done.body { drop_value(b); }
    });
    crate::forget::release(done.client);
    (done.then)(reply);
}

/// The client of `account`, kept alive for a request.
fn client(account: u64) -> Result<u64, &'static str> {
    if !ready() { return Err("requests aren't known on this Discord"); }
    if in_runtime(|| ()).is_none() { return Err("Discord has made no request yet"); }
    // SAFETY: a `&Client` points to the word holding the client's Arc.
    crate::forget::with_client(account, 0, |c| unsafe { *c }).filter(|&c| crate::forget::upgrade(c)).ok_or("the account's client is gone")
}

/// One request with `fields` as its JSON (none: no body). `then` runs on the main queue; not at all
/// if this fails.
///
/// # Safety
/// On Discord's main queue.
pub(crate) unsafe fn send(account: u64, method: HttpMethod, path: String, fields: &[(&str, String)], then: Then) -> Result<(), &'static str> {
    let json = serde_json::Value::Object(fields.iter().map(|(key, text)| (key.to_string(), text.as_str().into())).collect());
    send_body(account, method, path, || if fields.is_empty() { Some(None) } else { value(&json).map(|v| Some(Box::new(v))) }, then)
}

/// [`send`] with any JSON made of objects, arrays, texts and whole numbers.
///
/// # Safety
/// On Discord's main queue.
pub(crate) unsafe fn send_json(account: u64, method: HttpMethod, path: String, json: &serde_json::Value, then: Then) -> Result<(), &'static str> {
    send_body(account, method, path, || value(json).map(|v| Some(Box::new(v))), then)
}

unsafe fn send_body(account: u64, method: HttpMethod, path: String, body: impl FnOnce() -> Option<Option<Box<Value>>>, then: Then) -> Result<(), &'static str> {
    let client = client(account)?;
    let Some(body) = body() else { crate::forget::release(client); return Err("the request's body can't be made") };
    let options = options();
    let mut asked = request(method, &path, client + CLIENT_HTTP, &options);
    if let Some(b) = &body { asked[4] = &raw const **b as u64; }
    // `SEND` moves the struct into a box.
    let future = f::<unsafe extern "C-unwind" fn(*const [u64; 11]) -> Boxed>(SEND)(&asked);
    poll(Arc::new(Job(Mutex::new(Some(Running { future, _path: path, options: Some(options), body, client, then })))));
    Ok(())
}

/// A sticker to be made.
pub(crate) struct Sticker { pub name: String, pub description: String, pub tags: String, pub file: Vec<u8>, pub file_name: &'static str, pub mime: &'static str }

impl Sticker {
    /// In the order of an [`Upload`]. [`UPLOAD`] makes a form of them: "name", "tags" (`+0x18`) and
    /// "description" (`+0x30`) are plain fields; "file" gets the file's name (`+0x48`), its type
    /// (`+0x60`) and its bytes (`+0x78`), which `+0xcff157c` writes in that order.
    fn parts(&self) -> [&[u8]; 6] { [self.name.as_bytes(), self.tags.as_bytes(), self.description.as_bytes(), self.file_name.as_bytes(), self.mime.as_bytes(), &self.file] }
}

/// The six of [`Sticker::parts`]; then an optional hash of the file as it was chosen, which Vinny leaves out.
#[repr(C)] struct Upload([Text; 7]);

/// Makes `s` a sticker of `server`. As [`send`].
///
/// # Safety
/// On Discord's main queue.
pub(crate) unsafe fn upload(account: u64, server: u64, s: &Sticker, then: Then) -> Result<(), &'static str> {
    let client = client(account)?;
    let texts: Option<Vec<Text>> = s.parts().into_iter().map(|b| string(b)).collect();
    let Some(t) = texts else { crate::forget::release(client); return Err("no memory") };
    let upload = Upload([t[0], t[1], t[2], t[3], t[4], t[5], [u64::MAX, 0, 0]]);
    let boxed = in_runtime(|| f::<unsafe extern "C-unwind" fn(u64, u64, *const Upload) -> Boxed>(UPLOAD)(client + CLIENT_HTTP, server, &upload));
    let Some(boxed) = boxed else { crate::forget::release(client); return Err("Discord has made no request yet") };
    // The future inside is taken out: Vinny reads the reply itself. The box and the function in it need no drop.
    let future = (boxed.data as *const Boxed).read();
    crate::commands::free(boxed.data as *mut c_void);
    poll(Arc::new(Job(Mutex::new(Some(Running { future, _path: String::new(), options: None, body: None, client, then })))));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_upload_is_laid_out_as_discords() {
        assert_eq!((size_of::<Upload>(), size_of::<Value>(), size_of::<Was>()), (0xa8, 0x48, 0x50));
        let s = Sticker { name: "name".into(), description: "description".into(), tags: "tags".into(), file: b"file".into(), file_name: "sticker.png", mime: "image/png" };
        assert_eq!(s.parts(), [&b"name"[..], b"tags", b"description", b"sticker.png", b"image/png", b"file"]);
    }

    #[test]
    #[ignore = "needs the frozen Discord build"]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let file = std::fs::read(path).unwrap();
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in USED { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
        let code = |at: u64| u32::from_le_bytes(file[at as usize..at as usize + 4].try_into().unwrap());
        // Renaming: `bl MAP`, `bl TEXT`, `bl INSERT`; an upload: `bl BOXES`.
        // An upload: where each part is read (ldur/ldr q0, [x2, #offset]) and which place of the form's
        // four fields (0x60 bytes each, the text at +0x18; a file's type at +0x30, its bytes at +0x48) it is
        // written to: tags, description, file name, type, bytes.
        assert_eq!([code(0xcfb8780), code(0xcfb8788), code(0xcfb8790), code(0xcfb8794)], [0x3cc1_8040, 0x3c87_82a0, 0x3dc0_0c40, 0x3c8d_82a0]);
        assert_eq!([code(0xcfb879c), code(0xcfb87a0), code(0xcfb87b0), code(0xcfb87b4), code(0xcfb87b8), code(0xcfb87c0)], [0x9104_e2aa, 0x3cc4_8040, 0x3dc0_1840, 0x3d80_56a0, 0x9105_a2ac, 0x3cc7_8040]);
        for (at, text) in [(0x15e295b2, &b"name"[..]), (0x15e29aa0, b"tags"), (0x15e295b6, b"description"), (0x10a2ebd4, b"file")] { assert_eq!(&file[at..at + text.len()], text); }
        let bl = |at: u64, to: u64| assert_eq!(code(at), 0x9400_0000 | ((to as i64 - at as i64) / 4) as u32 & 0x03ff_ffff, "+{at:#x}");
        bl(0xcfb851c, MAP.0); bl(0xcfb8564, TEXT.0); bl(0xcfb859c, INSERT.0); bl(0xcfb8b3c, BOXES.0);
    }
}
