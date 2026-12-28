//! Sound for VoiceMessages: the microphone, a chosen file, Ogg Opus, the waveform and the preview.
//!
//! Everything is macOS's own: an audio unit records, ExtAudioFile reads files, AudioConverter makes
//! Opus and NSSound plays. macOS writes Opus only into CAF, so the Ogg around it is made here
//! (RFC 3533 and RFC 7845). A recording is only ever in memory. Nothing of it is logged.

use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{class, msg_send};
use objc2_foundation::{NSData, NSString};

/// Opus' rate, and what every clip has here.
pub(crate) const RATE: usize = 48_000;
/// Samples in a packet (20 ms).
const FRAME: usize = 960;
/// shortcut: 20 minutes at most, recorded or chosen; more needs the clip to go through a file.
pub(crate) const LONGEST: usize = 20 * 60;

/// Sound ready to send: mono at [`RATE`], and the same as a file.
pub(crate) struct Clip { pub samples: Vec<i16>, pub ogg: Vec<u8> }

impl Clip {
    pub(crate) fn seconds(&self) -> f64 { self.samples.len() as f64 / RATE as f64 }

    /// Samples at any rate, from the microphone.
    pub(crate) fn of_recording(samples: &[i16], rate: f64) -> Result<Clip, String> {
        let samples = resample(samples, rate)?;
        if samples.is_empty() { return Err("nothing was recorded".into()); }
        Ok(Clip { ogg: encode(&samples)?, samples })
    }

    /// Any sound file macOS can read. One that is Ogg Opus already is sent as it is.
    pub(crate) fn of_file(path: &Path) -> Result<Clip, String> {
        let samples = read_file(path)?;
        if samples.is_empty() { return Err("there is no sound in it".into()); }
        let bytes = std::fs::read(path).map_err(|e| e.kind().to_string())?;
        let ogg = if is_ogg_opus(&bytes) { bytes } else { encode(&samples)? };
        Ok(Clip { samples, ogg })
    }

    /// As a WAV file, for the preview.
    fn wav(&self) -> Vec<u8> {
        let size = self.samples.len() as u32 * 2;
        let mut out = Vec::with_capacity(44 + size as usize);
        out.extend(b"RIFF");
        out.extend((36 + size).to_le_bytes());
        out.extend(b"WAVEfmt ");
        for w in [16u32, 1 | 1 << 16, RATE as u32, RATE as u32 * 2, 2 | 16 << 16] { out.extend(w.to_le_bytes()); }
        out.extend(b"data");
        out.extend(size.to_le_bytes());
        out.extend(self.samples.iter().flat_map(|s| s.to_le_bytes()));
        out
    }
}

fn is_ogg_opus(b: &[u8]) -> bool { b.starts_with(b"OggS") && b.get(28..36) == Some(b"OpusHead") }

/// The bars Discord draws, as Vencord makes them: ten a second (32 to 256), louder if quiet.
pub(crate) fn waveform(samples: &[i16]) -> Vec<u8> {
    let bars = (samples.len() * 10 / RATE).clamp(32.min(samples.len()), 256);
    let per = samples.len().checked_div(bars).unwrap_or(0);
    let mut out: Vec<u8> = (0..bars).map(|bar| {
        let part = &samples[bar * per..(bar + 1) * per];
        let sum: f64 = part.iter().map(|s| (*s as f64 / 32768.0).powi(2)).sum();
        ((sum / per as f64).sqrt() * 255.0) as u8
    }).collect();
    let max = out.iter().copied().max().unwrap_or(0) as f64;
    if max > 0.0 {
        let ratio = 1.0 + (255.0 / max - 1.0) * (100.0 * (max / 255.0).powi(3)).min(1.0);
        for b in &mut out { *b = (*b as f64 * ratio).min(255.0) as u8; }
    }
    out
}

// ------------------------------------------------------------------ Ogg

fn crc(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |c, b| (0..8).fold(c ^ (*b as u32) << 24, |c, _| if c >> 31 == 1 { c << 1 ^ 0x04c1_1db7 } else { c << 1 }))
}

/// One page with whole packets.
fn page(out: &mut Vec<u8>, kind: u8, end: u64, number: u32, packets: &[Vec<u8>]) {
    let at = out.len();
    out.extend(b"OggS\0");
    out.push(kind);
    out.extend(end.to_le_bytes());
    out.extend(1u32.to_le_bytes()); // which stream: there is only one
    out.extend(number.to_le_bytes());
    out.extend([0; 4]);
    let lacing: Vec<u8> = packets.iter().flat_map(|p| std::iter::repeat_n(255, p.len() / 255).chain([(p.len() % 255) as u8])).collect();
    out.push(lacing.len() as u8);
    out.extend(lacing);
    for p in packets { out.extend(p); }
    let sum = crc(&out[at..]);
    out[at + 22..at + 26].copy_from_slice(&sum.to_le_bytes());
}

/// `skip`: samples the decoder leaves out at the start; `length`: of the sound itself.
fn ogg(packets: &[Vec<u8>], skip: u16, length: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut head = b"OpusHead\x01\x01".to_vec();
    head.extend(skip.to_le_bytes());
    head.extend((RATE as u32).to_le_bytes());
    head.extend([0; 3]);
    page(&mut out, 2, 0, 0, &[head]);
    let mut tags = b"OpusTags".to_vec();
    tags.extend(5u32.to_le_bytes());
    tags.extend(b"Vinny");
    tags.extend(0u32.to_le_bytes());
    page(&mut out, 0, 0, 1, &[tags]);
    // Half a second a page: 25 packets of at most 1275 bytes are 150 lengths, and 255 fit.
    let pages = packets.chunks(25);
    let last = pages.len();
    for (i, some) in pages.enumerate() {
        let end = ((i * 25 + some.len()) * FRAME) as u64;
        let (kind, end) = if i + 1 == last { (4, end.min((skip as usize + length) as u64)) } else { (0, end) };
        page(&mut out, kind, end, i as u32 + 2, some);
    }
    out
}

// ------------------------------------------------------------------ AudioToolbox

const fn four(s: &[u8; 4]) -> u32 { u32::from_be_bytes(*s) }

#[repr(C)] #[derive(Clone, Copy, Default, Debug)]
struct Format { rate: f64, id: u32, flags: u32, packet_bytes: u32, packet_frames: u32, frame_bytes: u32, channels: u32, bits: u32, zero: u32 }
/// An `AudioBufferList` of one buffer.
#[repr(C)] struct Buffers { count: u32, _gap: u32, channels: u32, size: u32, data: *mut c_void }
#[repr(C)] #[derive(Default)] struct Packet { start: i64, frames: u32, size: u32 }
#[repr(C)] struct Component { kind: u32, sub: u32, maker: u32, flags: u32, mask: u32 }
#[repr(C)] struct Property { selector: u32, scope: u32, element: u32 }
type Feed = extern "C" fn(*mut c_void, *mut u32, *mut Buffers, *mut *mut Packet, *mut c_void) -> i32;
type Heard = extern "C" fn(*mut c_void, *mut u32, *const c_void, u32, u32, *mut Buffers) -> i32;
#[repr(C)] struct Listener { heard: Heard, to: *const c_void }

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioConverterNew(from: *const Format, to: *const Format, out: *mut *mut c_void) -> i32;
    fn AudioConverterDispose(c: *mut c_void) -> i32;
    fn AudioConverterGetProperty(c: *mut c_void, id: u32, size: *mut u32, out: *mut c_void) -> i32;
    fn AudioConverterFillComplexBuffer(c: *mut c_void, feed: Feed, data: *mut c_void, packets: *mut u32, out: *mut Buffers, about: *mut Packet) -> i32;
    fn ExtAudioFileOpenURL(url: *const AnyObject, out: *mut *mut c_void) -> i32;
    fn ExtAudioFileDispose(f: *mut c_void) -> i32;
    fn ExtAudioFileGetProperty(f: *mut c_void, id: u32, size: *mut u32, out: *mut c_void) -> i32;
    fn ExtAudioFileSetProperty(f: *mut c_void, id: u32, size: u32, value: *const c_void) -> i32;
    fn ExtAudioFileRead(f: *mut c_void, frames: *mut u32, out: *mut Buffers) -> i32;
    fn AudioComponentFindNext(after: *mut c_void, what: *const Component) -> *mut c_void;
    fn AudioComponentInstanceNew(c: *mut c_void, out: *mut *mut c_void) -> i32;
    fn AudioComponentInstanceDispose(u: *mut c_void) -> i32;
    fn AudioUnitSetProperty(u: *mut c_void, id: u32, scope: u32, element: u32, value: *const c_void, size: u32) -> i32;
    fn AudioUnitGetProperty(u: *mut c_void, id: u32, scope: u32, element: u32, out: *mut c_void, size: *mut u32) -> i32;
    fn AudioUnitInitialize(u: *mut c_void) -> i32;
    fn AudioUnitUninitialize(u: *mut c_void) -> i32;
    fn AudioUnitRender(u: *mut c_void, flags: *mut u32, time: *const c_void, element: u32, frames: u32, out: *mut Buffers) -> i32;
    fn AudioOutputUnitStart(u: *mut c_void) -> i32;
    fn AudioOutputUnitStop(u: *mut c_void) -> i32;
}
#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(object: u32, what: *const Property, about: u32, more: *const c_void, size: *mut u32, out: *mut c_void) -> i32;
}

fn ok(status: i32, what: &str) -> Result<(), String> { if status == 0 { Ok(()) } else { Err(format!("{what} (macOS error {status})")) } }

/// Whole numbers of 16 bits, or floats of 32, the channels side by side.
fn pcm(rate: f64, channels: u32, float: bool) -> Format {
    let size = if float { 4 } else { 2 };
    // Packed, and float or signed.
    Format { rate, id: four(b"lpcm"), flags: 8 | if float { 1 } else { 4 }, packet_bytes: size * channels, packet_frames: 1, frame_bytes: size * channels, channels, bits: size * 8, zero: 0 }
}

/// Runs a converter over all of `samples`, `each` packets of at most `bytes` at a time.
struct Converter(*mut c_void);
impl Drop for Converter { fn drop(&mut self) { unsafe { AudioConverterDispose(self.0); } } }

impl Converter {
    fn new(from: Format, to: Format) -> Result<Converter, String> {
        let mut c = null_mut();
        ok(unsafe { AudioConverterNew(&from, &to, &mut c) }, "the sound can't be converted")?;
        Ok(Converter(c))
    }

    /// Hands each piece to `take`: its bytes and what is said about its first packet.
    fn run(&self, samples: &[i16], each: u32, bytes: usize, mut take: impl FnMut(&[u8], &Packet)) -> Result<(), String> {
        extern "C" fn feed(_: *mut c_void, packets: *mut u32, to: *mut Buffers, _: *mut *mut Packet, left: *mut c_void) -> i32 {
            // SAFETY: `left` is `run`'s own, and the slice outlives the converter's use of it.
            unsafe {
                let left = &mut *(left as *mut &[i16]);
                let (now, rest) = left.split_at((*packets as usize).min(left.len()));
                (*to).data = now.as_ptr() as *mut c_void;
                (*to).size = size_of_val(now) as u32;
                *packets = now.len() as u32;
                *left = rest;
            }
            0
        }
        let mut left = samples;
        let mut buffer = vec![0u8; bytes];
        loop {
            let (mut packets, mut about) = (each, Packet::default());
            let mut out = Buffers { count: 1, _gap: 0, channels: 1, size: bytes as u32, data: buffer.as_mut_ptr().cast() };
            ok(unsafe { AudioConverterFillComplexBuffer(self.0, feed, (&raw mut left).cast(), &mut packets, &mut out, if each == 1 { &mut about } else { null_mut() }) }, "the sound can't be converted")?;
            if packets == 0 { return Ok(()); }
            take(&buffer[..out.size as usize], &about);
        }
    }
}

fn resample(samples: &[i16], rate: f64) -> Result<Vec<i16>, String> {
    if rate == RATE as f64 { return Ok(samples.to_vec()); }
    let mut out = Vec::new();
    Converter::new(pcm(rate, 1, false), pcm(RATE as f64, 1, false))?
        .run(samples, 4096, 8192, |b, _| out.extend(b.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]))))?;
    Ok(out)
}

fn encode(samples: &[i16]) -> Result<Vec<u8>, String> {
    let opus = Format { rate: RATE as f64, id: four(b"opus"), packet_frames: FRAME as u32, channels: 1, ..Format::default() };
    let c = Converter::new(pcm(RATE as f64, 1, false), opus)?;
    let mut packets = Vec::new();
    c.run(samples, 1, 4000, |b, about| packets.push(b[about.start as usize..][..about.size as usize].to_vec()))?;
    // How many samples the encoder put before the sound.
    let (mut prime, mut size) = ([0u32; 2], 8);
    ok(unsafe { AudioConverterGetProperty(c.0, four(b"prim"), &mut size, prime.as_mut_ptr().cast()) }, "the sound can't be converted")?;
    Ok(ogg(&packets, prime[0] as u16, samples.len()))
}

fn read_file(path: &Path) -> Result<Vec<i16>, String> {
    struct File(*mut c_void);
    impl Drop for File { fn drop(&mut self) { unsafe { ExtAudioFileDispose(self.0); } } }
    let path = NSString::from_str(path.to_str().ok_or("its name can't be read")?);
    // SAFETY: documented calls with the types they take; `read` is as long as `out` says.
    unsafe {
        let url: Retained<AnyObject> = msg_send![class!(NSURL), fileURLWithPath: &*path];
        let mut f = null_mut();
        ok(ExtAudioFileOpenURL(&*url, &mut f), "macOS can't read it")?;
        let f = File(f);
        let (mut its, mut size) = (Format::default(), size_of::<Format>() as u32);
        ok(ExtAudioFileGetProperty(f.0, four(b"ffmt"), &mut size, (&raw mut its).cast()), "macOS can't read it")?;
        let channels = its.channels.clamp(1, 32);
        let ours = pcm(RATE as f64, channels, true);
        ok(ExtAudioFileSetProperty(f.0, four(b"cfmt"), size_of::<Format>() as u32, (&raw const ours).cast()), "macOS can't read it")?;
        let mut read = vec![0f32; 8192 * channels as usize];
        let mut out = Vec::new();
        loop {
            let mut frames = 8192;
            let mut to = Buffers { count: 1, _gap: 0, channels, size: size_of_val(&read[..]) as u32, data: read.as_mut_ptr().cast() };
            ok(ExtAudioFileRead(f.0, &mut frames, &mut to), "macOS can't read it")?;
            if frames == 0 { return Ok(out); }
            out.extend(read[..(frames * channels) as usize].chunks_exact(channels as usize).map(|c| whole(c.iter().sum::<f32>() / channels as f32)));
            if out.len() > LONGEST * RATE { return Err(format!("it is longer than {} minutes", LONGEST / 60)); }
        }
    }
}

fn whole(sample: f32) -> i16 { (sample * 32767.0) as i16 }

// ------------------------------------------------------------------ the microphone

/// An open microphone. Dropping it closes the microphone. Both can take a moment: not on the main thread.
pub(crate) struct Recorder { unit: *mut c_void, to: Arc<Heap>, rate: f64 }
// SAFETY: audio units may be used from any thread, and this one is only moved.
unsafe impl Send for Recorder {}

/// What the microphone's thread writes to.
struct Heap { unit: Mutex<usize>, samples: Mutex<Vec<i16>>, full: usize, failed: AtomicBool }

const GLOBAL: u32 = 0;
const INPUT: u32 = 1;
const OUTPUT: u32 = 2;
/// An audio unit's elements: the microphone, the speakers.
const MIC: u32 = 1;
const SPEAKERS: u32 = 0;

extern "C" fn heard(to: *mut c_void, flags: *mut u32, time: *const c_void, _: u32, frames: u32, _: *mut Buffers) -> i32 {
    let mut buffer = [0f32; 4096];
    if frames as usize > buffer.len() { return 0; }
    // SAFETY: `to` is the recorder's, which stops the unit before it lets go of it.
    let to = unsafe { &*(to as *const Heap) };
    let Ok(unit) = to.unit.try_lock().map(|u| *u) else { return 0 };
    let mut out = Buffers { count: 1, _gap: 0, channels: 1, size: frames * 4, data: buffer.as_mut_ptr().cast() };
    let status = unsafe { AudioUnitRender(unit as *mut c_void, flags, time, MIC, frames, &mut out) };
    if status != 0 { to.failed.store(true, Ordering::Relaxed); return status; }
    // Room for all of it was made at the start, so nothing is allocated here.
    if let Ok(mut all) = to.samples.lock() {
        let room = to.full - all.len().min(to.full);
        all.extend(buffer[..(frames as usize).min(room)].iter().map(|s| whole(s.clamp(-1.0, 1.0))));
    }
    0
}

/// What the voice processing plays: silence. Its one channel is one buffer.
extern "C" fn silence(_: *mut c_void, flags: *mut u32, _: *const c_void, _: u32, _: u32, out: *mut Buffers) -> i32 {
    // SAFETY: macOS gives a buffer of the size it says, and may give none.
    unsafe {
        if let Some(out) = out.as_ref().filter(|o| o.count > 0 && !o.data.is_null()) { std::ptr::write_bytes(out.data as *mut u8, 0, out.size as usize); }
        if let Some(flags) = flags.as_mut() { *flags |= 1 << 4; } // kAudioUnitRenderAction_OutputIsSilence
    }
    0
}

impl Recorder {
    /// Opens the default microphone; `processed`: through macOS's voice processing, which takes
    /// out echo and noise. The caller has asked for macOS's permission.
    pub(crate) fn start(processed: bool) -> Result<Recorder, String> {
        if !processed { return Recorder::open(false); }
        let asked = std::time::Instant::now();
        Recorder::open(true).inspect(|_| {
            crate::log(&format!("VoiceMessages: recording with noise suppression and echo cancellation, after {} ms", asked.elapsed().as_millis()));
        }).or_else(|e| {
            crate::log(&format!("VoiceMessages: recording without noise suppression and echo cancellation: {e}"));
            Recorder::open(false)
        })
    }

    fn open(processed: bool) -> Result<Recorder, String> {
        const NO: &str = "the microphone can't be opened";
        let what = Component { kind: four(b"auou"), sub: four(if processed { b"vpio" } else { b"ahal" }), maker: four(b"appl"), flags: 0, mask: 0 };
        // SAFETY: documented calls with the types they take. From here on dropping `r` puts all away.
        unsafe {
            let component = AudioComponentFindNext(null_mut(), &what);
            if component.is_null() { return Err(NO.into()); }
            let mut unit = null_mut();
            ok(AudioComponentInstanceNew(component, &mut unit), NO)?;
            let heap = Heap { unit: Mutex::new(unit as usize), samples: Mutex::new(Vec::new()), full: 0, failed: AtomicBool::new(false) };
            let mut r = Recorder { unit, to: Arc::new(heap), rate: 0.0 };
            let set = |id, scope, element, value: *const c_void, size: usize| AudioUnitSetProperty(unit, id, scope, element, value, size as u32);
            let (on, off) = (1u32, 0u32);
            const USE: u32 = 2003;
            ok(set(USE, INPUT, MIC, (&raw const on).cast(), 4), NO)?;
            if processed {
                // Other sounds aren't made quieter than need be: {advanced: no, level: the least}.
                let duck = [0u32, 10];
                set(2108, GLOBAL, SPEAKERS, duck.as_ptr().cast(), 8);
            } else {
                ok(set(USE, OUTPUT, SPEAKERS, (&raw const off).cast(), 4), NO)?;
                let (mut device, mut size) = (0u32, 4);
                let default = Property { selector: four(b"dIn "), scope: four(b"glob"), element: 0 };
                ok(AudioObjectGetPropertyData(1, &default, 0, null(), &mut size, (&raw mut device).cast()), NO)?;
                if device == 0 { return Err("there is no microphone".into()); }
                ok(set(2000, GLOBAL, 0, (&raw const device).cast(), 4), NO)?;
            }
            let (mut its, mut size) = (Format::default(), size_of::<Format>() as u32);
            ok(AudioUnitGetProperty(unit, 8, INPUT, MIC, (&raw mut its).cast(), &mut size), NO)?;
            if its.rate < 1.0 || its.channels == 0 { return Err("there is no microphone".into()); }
            r.rate = its.rate;
            let ours = pcm(its.rate, 1, true);
            ok(set(8, OUTPUT, MIC, (&raw const ours).cast(), size_of::<Format>()), NO)?;
            if processed {
                // It only starts if what it plays has the same format as what it records. It plays nothing.
                ok(set(8, INPUT, SPEAKERS, (&raw const ours).cast(), size_of::<Format>()), NO)?;
                let nothing = Listener { heard: silence, to: null() };
                ok(set(23, INPUT, SPEAKERS, (&raw const nothing).cast(), size_of::<Listener>()), NO)?;
            }
            // The memory is only taken as it is written to.
            let full = (its.rate as usize).saturating_mul(LONGEST);
            r.to = Arc::new(Heap { unit: Mutex::new(unit as usize), samples: Mutex::new(Vec::with_capacity(full)), full, failed: AtomicBool::new(false) });
            let listener = Listener { heard, to: Arc::as_ptr(&r.to).cast() };
            ok(set(2005, GLOBAL, 0, (&raw const listener).cast(), size_of::<Listener>()), NO)?;
            ok(AudioUnitInitialize(unit), NO)?;
            ok(AudioOutputUnitStart(unit), NO)?;
            Ok(r)
        }
    }

    /// Whether as much as is kept has been recorded.
    pub(crate) fn full(&self) -> bool { self.to.samples.lock().is_ok_and(|s| s.len() >= self.to.full) }

    /// Closes the microphone; what was recorded.
    pub(crate) fn finish(self) -> Result<Clip, String> {
        let (to, rate) = (self.to.clone(), self.rate);
        drop(self);
        let samples = std::mem::take(&mut *to.samples.lock().map_err(|_| "the recording is broken")?);
        if samples.is_empty() && to.failed.load(Ordering::Relaxed) { return Err("the microphone gave no sound".into()); }
        Clip::of_recording(&samples, rate)
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        // Stopping waits for the microphone's thread to be done with `to`.
        unsafe {
            AudioOutputUnitStop(self.unit);
            AudioUnitUninitialize(self.unit);
            AudioComponentInstanceDispose(self.unit);
        }
    }
}

// ------------------------------------------------------------------ the preview

/// A clip that can be played. Main thread.
pub(crate) struct Player(Retained<AnyObject>);
// SAFETY: made, used and dropped on the main thread only (`voice_messages.rs`).
unsafe impl Send for Player {}

impl Player {
    pub(crate) fn new(clip: &Clip) -> Option<Player> {
        let sound: &AnyClass = class!(NSSound);
        // SAFETY: `initWithData:` takes NSData and gives nil for what it can't play.
        unsafe {
            let new: objc2::rc::Allocated<AnyObject> = msg_send![sound, alloc];
            let made: Option<Retained<AnyObject>> = msg_send![new, initWithData: &*NSData::with_bytes(&clip.wav())];
            made.map(Player)
        }
    }
    pub(crate) fn playing(&self) -> bool { let b: Bool = unsafe { msg_send![&*self.0, isPlaying] }; b.as_bool() }
    /// How far it is, in seconds.
    pub(crate) fn at(&self) -> f64 { unsafe { msg_send![&*self.0, currentTime] } }
    /// Plays from `at` seconds.
    pub(crate) fn play(&self, at: f64) { unsafe { let _: () = msg_send![&*self.0, setCurrentTime: at]; let _: Bool = msg_send![&*self.0, play]; } }
    pub(crate) fn stop(&self) { unsafe { let _: Bool = msg_send![&*self.0, stop]; } }
}
impl Drop for Player { fn drop(&mut self) { self.stop(); } }

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: usize, seconds: f64) -> Vec<i16> {
        (0..(rate as f64 * seconds) as usize).map(|i| ((i as f64 * 440.0 * std::f64::consts::TAU / rate as f64).sin() * 8000.0) as i16).collect()
    }

    #[test]
    fn a_page_has_the_checksum_ogg_wants() {
        // The check value of this checksum (CRC-32, 0x04C11DB7, not reflected, starting at 0).
        assert_eq!(crc(b"123456789"), 0x89a1_897f);
        let mut out = Vec::new();
        page(&mut out, 4, 960, 2, &[vec![7; 255], vec![8; 3]]);
        assert_eq!((&out[..6], out[26], &out[27..30], out.len()), (&b"OggS\0\x04"[..], 3, &[255, 0, 3][..], 30 + 258));
        let sum = u32::from_le_bytes(out[22..26].try_into().unwrap());
        out[22..26].fill(0);
        assert_eq!(crc(&out), sum);
    }

    #[test]
    fn a_recording_becomes_a_file_macos_reads_back() {
        for rate in [16_000, 44_100, 48_000] {
            let clip = Clip::of_recording(&tone(rate, 2.0), rate as f64).unwrap();
            assert!((clip.seconds() - 2.0).abs() < 0.01, "{rate}: {}", clip.seconds());
            assert!(is_ogg_opus(&clip.ogg) && clip.ogg.len() < 40_000, "{rate}: {}", clip.ogg.len());
            let path = std::env::temp_dir().join(format!("vinny-voice-audio-{}-{rate}.ogg", std::process::id()));
            std::fs::write(&path, &clip.ogg).unwrap();
            let back = Clip::of_file(&path);
            std::fs::remove_file(&path).unwrap();
            let back = back.unwrap();
            assert_eq!(back.ogg, clip.ogg, "Ogg Opus is sent as it is");
            assert!((back.seconds() - 2.0).abs() < 0.03, "{rate}: {}", back.seconds());
            let loud = |s: &[i16]| (s.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / s.len() as f64).sqrt();
            assert!((loud(&back.samples) / loud(&clip.samples) - 1.0).abs() < 0.1, "the same loudness");
        }
    }

    #[test]
    fn another_sound_file_is_made_ogg_opus() {
        let path = std::env::temp_dir().join(format!("vinny-voice-audio-{}.wav", std::process::id()));
        std::fs::write(&path, Clip { samples: tone(RATE, 1.0), ogg: vec![] }.wav()).unwrap();
        let clip = Clip::of_file(&path);
        std::fs::write(&path, b"not a sound").unwrap();
        let none = Clip::of_file(&path);
        std::fs::remove_file(&path).unwrap();
        let clip = clip.unwrap();
        assert!(is_ogg_opus(&clip.ogg) && clip.samples.len() == RATE);
        assert!(Player::new(&clip).is_some_and(|p| !p.playing() && p.at() == 0.0), "macOS can play the preview");
        assert!(none.is_err());
        assert!(Clip::of_recording(&[], 48_000.0).is_err());
    }

    #[test]
    fn the_waveform_is_vencords() {
        assert_eq!(waveform(&[]), Vec::<u8>::new());
        assert_eq!(waveform(&vec![0; RATE]), vec![0; 32], "silence, and at least 32 bars");
        assert_eq!(waveform(&tone(RATE, 100.0)).len(), 256);
        assert_eq!(waveform(&tone(RATE, 5.0)).len(), 50);
        // An even sound louder than about a fifth fills the bars.
        assert!(waveform(&vec![8192; RATE]).iter().all(|b| *b >= 254));
        // A very quiet one stays quiet.
        assert!(waveform(&vec![300; RATE]).iter().all(|b| *b < 10));
    }
}
