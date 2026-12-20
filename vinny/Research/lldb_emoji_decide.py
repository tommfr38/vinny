# Replays deleted_media.rs's emoji decision at the image fill (+0xa0ac858), read-only (agent 8, 2026-12-19).
# Classes that deleted_media.rs grays: custom-emoji-loader, url-loader:cdn-emoji, path:emoji-path.
# Prints counts of (class, closure check, bounds size, next sprite size from paint_image, stack slots). No ids, no URLs:
# a URL is reduced to "emoji-path" or its first path segment.
import sys, time, collections, struct, re
sys.path.insert(0, sys.argv[1])
import lldb
pid = int(sys.argv[2]); secs = float(sys.argv[3])
dbg = lldb.SBDebugger.Create(); dbg.SetAsync(False)
t = dbg.CreateTarget(""); err = lldb.SBError()
p = t.AttachToProcessWithID(lldb.SBListener(), pid, err)
if not err.Success(): print("attach failed", err); sys.exit(1)
base = t.GetModuleAtIndex(0).GetObjectFileHeaderAddress().GetLoadAddress(t)
FILL, INS, ROW, EMO = base + 0xa0ac858, base + 0x9f03100, base + 0x54f94ec, base + 0xa105708
bps = {t.BreakpointCreateByAddress(a).GetID(): a for a in (FILL, INS, ROW, EMO)}
def rd(a, n):
    e = lldb.SBError(); b = p.ReadMemory(a, n, e)
    return b if e.Success() else None
q = lambda a: struct.unpack("<Q", rd(a, 8))[0]
emoji_re = re.compile(rb"^emoji/[0-9a-fA-F]{1,6}(-[0-9a-fA-F]{1,6})*\.svg$")
def smol(a):
    b = rd(a, 24)
    if not b: return None
    tag = b[0]
    if tag <= 0x17: return b[1:1+tag]
    ptr, n = struct.unpack("<QQ", b[8:24])
    if tag == 0x18 and 0 < n < 512: return rd(ptr, n)
    if tag == 0x19 and 0 < n < 512: return rd(ptr + 16, n)
    return None
cdn_emoji = re.compile(rb"^https?://[^/]+/emojis/[0-9]{1,20}\.[A-Za-z0-9]{1,5}(\?.*)?$")
def shape(u):
    if u is None: return "no-url"
    if emoji_re.match(u): return "emoji-path"
    if cdn_emoji.match(u): return "cdn-emoji"
    m = re.match(rb"^([a-z]+://)?([^/]*)/?([^/?]*)", u)
    return ("url:" + (m.group(1) or b"").decode() + ("host" if m.group(2) else "") + "/" + re.sub(r"[0-9]+", "#", (m.group(3) or b"").decode("utf-8", "replace"))[:20]) if m else "?"
def stack(w):
    b = rd(w + 0x2ca0, 16); ptr, n = struct.unpack("<QQ", b)
    if not (0 < n < 64): return ()
    return tuple(v >> 32 for v in struct.unpack("<%dQ" % n, rd(ptr, n * 8)))
counts = collections.Counter(); rows = set(); last = None
dbg.SetAsync(True); p.Continue()
end = time.time() + secs; lst = dbg.GetListener(); ev = lldb.SBEvent()
while time.time() < end:
    if not lst.WaitForEvent(1, ev): continue
    if p.GetState() != lldb.eStateStopped: continue
    for i in range(p.GetNumThreads()):
        th = p.GetThreadAtIndex(i)
        if th.GetStopReason() != lldb.eStopReasonBreakpoint: continue
        f = th.GetFrameAtIndex(0); a = bps.get(th.GetStopReasonDataAtIndex(0))
        r = lambda n: f.FindRegister(n).GetValueAsUnsigned()
        try:
            if a == ROW:
                rows.add(q(r("x2") + 8) >> 32); continue
            if a == EMO:
                counts[("paint_emoji", stack(r("x0"))[-2:])] += 1; continue
            if a == INS:
                if r("lr") - base == 0xa106768 and last is not None:
                    b = rd(r("x1") + 0x30, 16); size = tuple(round(v / 2) for v in struct.unpack("<4f", b))[2:]
                    gs = struct.unpack("<I", rd(r("x1") + 0x28, 4))[0]
                    counts[last + ("sprite", size, "sprite gray", gs)] += 1
                last = None; continue
            c, w = r("x0"), r("x1")
            img = q(c); tag = q(img + 0x4f0)
            if tag == 0: cls = "path:" + shape(smol(img + 0x4f8))
            elif tag == 4:
                arc, vt = q(img + 0x4f8), q(img + 0x500)
                if vt == base + 0x18c994e0: cls = "custom-emoji-loader"
                elif vt == base + 0x18d53bb8: cls = "url-loader:" + shape(smol(arc + 0x50))
                else: cls = "other-custom"
            else: last = None; continue
            okc = q(c + 0x38) == img + 0x531
            bb = rd(q(c + 0x50), 16); bsz = tuple(round(v) for v in struct.unpack("<4f", bb))[2:] if bb else None
            st = stack(w)
            known = [s for s in st if s in rows]
            last = (cls, "C+0x38 ok" if okc else "C+0x38 BAD", "gray byte", rd(img + 0x531, 1)[0], "box", bsz, "top2", st[-2:], "row drawn on stack" if known else "")
        except Exception as ex:
            counts[("err", str(ex)[:50])] += 1
    p.Continue()
for b in bps: t.BreakpointDelete(b)
p.Detach()
print("rows drawn (slots):", sorted(rows))
for k, v in sorted(counts.items(), key=lambda kv: -kv[1]): print(v, k)
