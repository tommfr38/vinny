//! A minimal Mach-O reader: 64-bit, thin or fat (arm64 slice), no allocation-heavy parsing.

#[derive(Clone, Debug)]
pub struct Section { pub segment: String, pub name: String, pub addr: u64, pub size: u64, pub offset: u64 }

pub struct MachO<'a> {
    /// The arm64 image (the slice, for fat files).
    pub data: &'a [u8],
    pub sections: Vec<Section>,
    /// Start addresses of every function (LC_FUNCTION_STARTS), sorted.
    pub functions: Vec<u64>,
    /// vmaddr of __TEXT (the image's preferred load address).
    pub text_base: u64,
}

fn u32le(d: &[u8], o: usize) -> Option<u32> { Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?)) }
fn u64le(d: &[u8], o: usize) -> Option<u64> { Some(u64::from_le_bytes(d.get(o..o + 8)?.try_into().ok()?)) }
fn u32be(d: &[u8], o: usize) -> Option<u32> { Some(u32::from_be_bytes(d.get(o..o + 4)?.try_into().ok()?)) }
fn name16(d: &[u8], o: usize) -> String {
    let b = d.get(o..o + 16).unwrap_or(&[]);
    String::from_utf8_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]).into_owned()
}

const MH_MAGIC_64: u32 = 0xfeed_facf;
const FAT_MAGIC: u32 = 0xcafe_babe;
const CPU_ARM64: u32 = 0x0100_000c;

impl<'a> MachO<'a> {
    pub fn parse(file: &'a [u8]) -> Result<Self, String> {
        let data = if u32be(file, 0) == Some(FAT_MAGIC) {
            let n = u32be(file, 4).ok_or("short fat header")? as usize;
            (0..n).find_map(|i| {
                let o = 8 + i * 20;
                (u32be(file, o)? == CPU_ARM64).then(|| {
                    let (off, size) = (u32be(file, o + 8)? as usize, u32be(file, o + 12)? as usize);
                    file.get(off..off + size)
                })?
            }).ok_or("no arm64 slice")?
        } else { file };
        if u32le(data, 0) != Some(MH_MAGIC_64) { return Err("not a 64-bit Mach-O".into()); }
        let ncmds = u32le(data, 16).ok_or("short header")? as usize;
        let (mut sections, mut functions, mut text_base) = (Vec::new(), Vec::new(), 0);
        let mut starts: Option<(usize, usize)> = None;
        let mut o = 32;
        for _ in 0..ncmds {
            let (cmd, size) = (u32le(data, o).ok_or("bad load command")?, u32le(data, o + 4).ok_or("bad load command")? as usize);
            match cmd {
                0x19 => { // LC_SEGMENT_64
                    let seg = name16(data, o + 8);
                    if seg == "__TEXT" { text_base = u64le(data, o + 24).unwrap_or(0); }
                    let nsects = u32le(data, o + 64).unwrap_or(0) as usize;
                    for s in 0..nsects {
                        let so = o + 72 + s * 80;
                        sections.push(Section {
                            name: name16(data, so), segment: name16(data, so + 16),
                            addr: u64le(data, so + 32).unwrap_or(0), size: u64le(data, so + 40).unwrap_or(0),
                            offset: u32le(data, so + 48).unwrap_or(0) as u64,
                        });
                    }
                }
                0x26 => starts = Some((u32le(data, o + 8).unwrap_or(0) as usize, u32le(data, o + 12).unwrap_or(0) as usize)), // LC_FUNCTION_STARTS
                _ => {}
            }
            o += size;
        }
        if let Some((off, len)) = starts {
            // ULEB128 deltas from __TEXT's vmaddr.
            let mut addr = text_base;
            let (mut i, end) = (off, (off + len).min(data.len()));
            while i < end {
                let (mut v, mut shift) = (0u64, 0);
                loop {
                    let b = data[i]; i += 1;
                    v |= ((b & 0x7f) as u64) << shift; shift += 7;
                    if b & 0x80 == 0 || i >= end { break; }
                }
                if v == 0 { break; }
                addr += v;
                functions.push(addr);
            }
        }
        Ok(MachO { data, sections, functions, text_base })
    }

    pub fn section(&self, segment: &str, name: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.segment == segment && s.name == name)
    }

    pub fn bytes(&self, s: &Section) -> &'a [u8] {
        self.data.get(s.offset as usize..(s.offset + s.size) as usize).unwrap_or(&[])
    }

    /// The function containing `addr` (its start), from LC_FUNCTION_STARTS.
    pub fn function_of(&self, addr: u64) -> Option<u64> {
        let i = self.functions.partition_point(|&f| f <= addr);
        (i > 0).then(|| self.functions[i - 1])
    }
}
