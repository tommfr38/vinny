# Checks many hook points of a running Discord in one session (Xcode's python3).
#   xcrun python3 lldb_probe.py PID SECONDS SPEC...
# SPEC = OFFSET:LABEL:MAXHITS:EXPR,EXPR...[:ret=EXPR,EXPR]
#   EXPR = x1 | x0+0x88 | x1+0x8>0xb0 (follow a pointer) | eq(A;B) (1 if the same)
#          | off(A) (as an offset in the binary)
#   ret= prints EXPRs when the function returns; registers in them are the ones at entry,
#        r0 and r1 are the x0 and x1 it returned.
# A breakpoint is removed after MAXHITS, so a hot function doesn't stay slow.
# D15: ids, pointers, tags, lengths and flags only. Never point an EXPR at text.
import re, sys, time
sys.path.append("/Applications/Xcode.app/Contents/SharedFrameworks/LLDB.framework/Resources/Python")
import lldb
pid, secs = int(sys.argv[1]), float(sys.argv[2])
dbg = lldb.SBDebugger.Create(); dbg.SetAsync(True)
t = dbg.CreateTarget(""); lis = dbg.GetListener(); err = lldb.SBError()
p = t.AttachToProcessWithID(lis, pid, err)
if not err.Success(): print("attach failed:", err); sys.exit(1)
ev = lldb.SBEvent(); end = time.time() + 30
while p.GetState() != lldb.eStateStopped and time.time() < end: lis.WaitForEvent(1, ev)
base = t.GetModuleAtIndex(0).GetObjectFileHeaderAddress().GetLoadAddress(t)
def off(a): return f"+{a - base:#x}" if 0 <= a - base < 0x20000000 else f"{a:#x}"
specs = {}
for s in sys.argv[3:]:
    parts = s.split(":"); o = int(parts[0], 16); ret = [x[4:] for x in parts[4:] if x.startswith("ret=")]
    bp = t.BreakpointCreateByAddress(base + o)
    specs[bp.GetID()] = dict(bp=bp, label=parts[1], max=int(parts[2]), ex=[e for e in parts[3].split(",") if e], ret=ret[0].split(",") if ret else [], n=0)
def value(e, regs):
    m = re.match(r"eq\((.*);(.*)\)$", e)
    if m: a, b = value(m[1], regs), value(m[2], regs); return None if a is None or b is None else int(a == b)
    if e.startswith("off("): return value(e[4:-1], regs)
    reg, _, rest = e.partition("+"); v = regs(reg)
    if not rest: return v
    for o in rest.split(">"):
        er = lldb.SBError(); v = p.ReadUnsignedFromMemory(v + int(o, 16), 8, er)
        if not er.Success(): return None
    return v
def line(exs, regs):
    out = []
    for e in exs:
        v = value(e, regs); out.append(f"{e}=" + ("?" if v is None else off(v) if e.startswith("off(") else f"{v:#x}"))
    return " ".join(out)
returns = {}
print("attached", flush=True); p.Continue(); t0 = time.time()
while time.time() - t0 < secs:
    if not lis.WaitForEvent(1, ev) or not lldb.SBProcess.EventIsProcessEvent(ev): continue
    s = lldb.SBProcess.GetStateFromEvent(ev)
    if s in (lldb.eStateExited, lldb.eStateCrashed): print("process state", s, flush=True); break
    if s != lldb.eStateStopped or lldb.SBProcess.GetRestartedFromEvent(ev): continue
    for th in p:
        why = th.GetStopReason()
        if why in (lldb.eStopReasonException, lldb.eStopReasonSignal): print("STOP", th.GetStopDescription(200), flush=True)
        if why != lldb.eStopReasonBreakpoint: continue
        fr = th.GetFrameAtIndex(0); now = {f"x{i}": fr.FindRegister(f"x{i}").GetValueAsUnsigned() for i in range(0, 29)}; now["lr"] = fr.FindRegister("lr").GetValueAsUnsigned()
        when = f"{time.time() - t0:6.1f}s"
        for k in range(0, th.GetStopReasonDataCount(), 2):
            b = th.GetStopReasonDataAtIndex(k)
            if b in returns:
                label, exs, entry = returns.pop(b); t.BreakpointDelete(b); entry = dict(entry, r0=now["x0"], r1=now["x1"])
                print(f"{when}   {label} returned: {line(exs, lambda r: entry.get(r, 0))}", flush=True)
            elif b in specs:
                d = specs[b]; d["n"] += 1
                bt = " ".join(off(th.GetFrameAtIndex(i).GetPC()) for i in range(1, min(th.GetNumFrames(), 6)))
                print(f"{when} {d['label']} #{d['n']} thread {th.GetIndexID()} {line(d['ex'], lambda r: now.get(r, 0))} | {bt}", flush=True)
                if d["ret"]:
                    rb = t.BreakpointCreateByAddress(now["lr"]); rb.SetThreadID(th.GetThreadID()); returns[rb.GetID()] = (f"{d['label']} #{d['n']}", d["ret"], now)
                if d["n"] >= d["max"]: d["bp"].SetEnabled(False)
    p.Continue()
p.Stop(); end = time.time() + 5
while p.GetState() != lldb.eStateStopped and time.time() < end: lis.WaitForEvent(1, ev)
t.DeleteAllBreakpoints(); p.Detach()
print("hits:", {d["label"]: d["n"] for d in specs.values()}); print("detached", flush=True)
