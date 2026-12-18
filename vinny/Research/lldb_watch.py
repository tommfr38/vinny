# Standalone lldb watcher for Vinny research (run with Xcode's python3).
# Breakpoints on Phoenix offsets (from vmaddr 0x100000000); each hit is printed
# as raw register values and a backtrace of offsets, then the process goes on.
# Detaches after the given seconds. Standalone on purpose: an in-lldb Python
# callback that sleeps freezes Discord at the breakpoint.
#
#   xcrun python3 lldb_watch.py PID OFF[,OFF...] SECONDS [MAXHITS] [REGS] [MEMS]
#
# REGS: comma list (default x0,x1,x2,x3,x8,lr).
# MEMS: 8-byte words to print, [BP@]REG+OFF[>OFF...]: x0+0x38 = [x0+0x38];
#   0x3d37de8@x1+0x0>0x18 = [[x1]+0x18], only at the breakpoint +0x3d37de8.
# RETS=OFF,OFF (environment): also print x0/x1 when those functions return.
# BT=N (environment): backtrace depth (default 16).
# Any exception or signal stop is printed too (STOP ..., with 60 frames).
# D15: print only ids, pointers, tags and flags. Never point MEMS at text, and
# never paste a user id into the vault.
import sys, time
sys.path.append("/Applications/Xcode.app/Contents/SharedFrameworks/LLDB.framework/Resources/Python")
import lldb

pid = int(sys.argv[1])
offs = [int(x, 16) for x in sys.argv[2].split(",")]
secs = float(sys.argv[3])
maxhits = int(sys.argv[4]) if len(sys.argv) > 4 else 5
regnames = sys.argv[5].split(",") if len(sys.argv) > 5 else ["x0", "x1", "x2", "x3", "x8", "lr"]
mems = []
for m in (sys.argv[6].split(",") if len(sys.argv) > 6 else []):
    only = None
    if "@" in m:
        only, m = m.split("@"); only = int(only, 16)
    chain = m.split(">")
    reg, o = chain[0].split("+")
    mems.append((only, m, reg, [int(o, 16)] + [int(x, 16) for x in chain[1:]]))

dbg = lldb.SBDebugger.Create()
dbg.SetAsync(True)
target = dbg.CreateTarget("")
listener = dbg.GetListener()
err = lldb.SBError()
process = target.AttachToProcessWithID(listener, pid, err)
if not err.Success():
    print("attach failed:", err); sys.exit(1)

def wait_state(want, timeout=10):
    end = time.time() + timeout
    ev = lldb.SBEvent()
    while time.time() < end:
        if listener.WaitForEvent(1, ev) and lldb.SBProcess.EventIsProcessEvent(ev):
            if lldb.SBProcess.GetStateFromEvent(ev) == want:
                return True
        if process.GetState() == want:
            return True
    return process.GetState() == want

wait_state(lldb.eStateStopped)
# Discord's own binary, by name (module 0 isn't always it).
# Don't attach before READY: attaching while Vinny was still starting crashed
# Discord three times on 2026-12-18 (an EXC_BREAKPOINT outside Discord's
# binary, with the address right too), whatever the breakpoint.
exe = next((target.GetModuleAtIndex(i) for i in range(target.GetNumModules())
            if target.GetModuleAtIndex(i).GetFileSpec().GetFilename() == "Discord"), None)
hdr = exe.GetObjectFileHeaderAddress().GetLoadAddress(target) if exe else lldb.LLDB_INVALID_ADDRESS
if hdr == lldb.LLDB_INVALID_ADDRESS:
    print("Discord's binary isn't loaded yet; detaching without a breakpoint", flush=True)
    process.Detach()
    sys.exit(1)
print(f"attached; header at {hdr:#x}", flush=True)
bps = []
for o in offs:
    bp = target.BreakpointCreateByAddress(hdr + o)
    bps.append(bp)
    print(f"bp +{o:#x} locations={bp.GetNumLocations()}", flush=True)

hits = {}
import os
rets = set(int(x, 16) for x in os.environ.get("RETS", "").split(",") if x)
retbps = {}  # bp id -> label
def off(a):
    o = a - hdr
    return f"+{o:#x}" if 0 <= o < 0x20000000 else f"{a:#x}"

process.Continue()
end = time.time() + secs
ev = lldb.SBEvent()
try:
    while time.time() < end:
        if not listener.WaitForEvent(1, ev):
            continue
        if not lldb.SBProcess.EventIsProcessEvent(ev):
            continue
        st = lldb.SBProcess.GetStateFromEvent(ev)
        if st == lldb.eStateExited or st == lldb.eStateCrashed:
            print("process state", st, flush=True); break
        if st != lldb.eStateStopped:
            continue
        for th in process:
            if th.GetStopReason() in (lldb.eStopReasonException, lldb.eStopReasonSignal):
                # A fault: where, and how it got there (once per thread and place).
                fr = th.GetFrameAtIndex(0)
                print(f"STOP {th.GetStopDescription(200)} t={th.GetName()} at {off(fr.GetPC())}", flush=True)
                print("   bt " + " ".join(off(th.GetFrameAtIndex(i).GetPC()) for i in range(0, min(th.GetNumFrames(), 60))), flush=True)
                continue
            if th.GetStopReason() != lldb.eStopReasonBreakpoint:
                continue
            fr = th.GetFrameAtIndex(0)
            key = fr.GetPC() - hdr
            bpid = th.GetStopReasonDataAtIndex(0)
            if bpid in retbps:
                label = retbps.pop(bpid)
                target.BreakpointDelete(bpid)
                print(f"   RET {label}: x0={fr.FindRegister('x0').GetValueAsUnsigned():#x} x1={fr.FindRegister('x1').GetValueAsUnsigned():#x}", flush=True)
                continue
            n = hits.get(key, 0) + 1
            hits[key] = n
            if n > maxhits:
                continue
            regs = " ".join(f"{r}={fr.FindRegister(r).GetValueAsUnsigned():#x}" for r in regnames)
            for only, label, reg, offs in mems:
                if only is not None and only != key: continue
                v = fr.FindRegister(reg).GetValueAsUnsigned()
                ok = True
                for n_, o in enumerate(offs):
                    e = lldb.SBError()
                    v = process.ReadUnsignedFromMemory(v + o, 8, e)
                    if not e.Success(): ok = False; break
                regs += f" [{label}]=" + (f"{v:#x}" if ok else "?")
            bt = " ".join(off(th.GetFrameAtIndex(i).GetPC()) for i in range(1, min(th.GetNumFrames(), int(__import__("os").environ.get("BT", "16")))))
            print(f"HIT +{key:#x} #{n} t={th.GetName()} {regs}\n   bt {bt}", flush=True)
            if key in rets:
                lr = fr.FindRegister("lr").GetValueAsUnsigned()
                rb = target.BreakpointCreateByAddress(lr)
                rb.SetThreadID(th.GetThreadID())
                retbps[rb.GetID()] = f"+{key:#x} #{n}"
        process.Continue()
finally:
    process.Stop()
    wait_state(lldb.eStateStopped, 5)
    for bp in bps:
        target.BreakpointDelete(bp.GetID())
    for bpid in list(retbps):
        target.BreakpointDelete(bpid)
    print("hits:", {f"+{k:#x}": v for k, v in hits.items()}, flush=True)
    process.Detach()
    print("detached", flush=True)
