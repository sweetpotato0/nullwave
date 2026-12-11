#!/usr/bin/env python3
"""Sample a running macOS app and its current descendants without reading their arguments."""
import argparse
import ctypes
import statistics
import subprocess
import time


class Usage(ctypes.Structure):
    # rusage_info_v0 from <sys/resource.h>
    _fields_ = [("uuid", ctypes.c_ubyte * 16)] + [
        (name, ctypes.c_uint64) for name in
        ("user", "system", "package_wakeups", "interrupt_wakeups", "pageins",
         "wired", "resident", "footprint", "start", "exit")
    ]


class Timebase(ctypes.Structure):
    _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]


def snapshot(pid, libproc):
    children = {}
    for line in subprocess.check_output(["/bin/ps", "-A", "-o", "pid=,ppid="], text=True).splitlines():
        child, parent = map(int, line.split())
        children.setdefault(parent, []).append(child)
    pending = [pid]
    result = {}
    while pending:
        current = pending.pop()
        pending.extend(children.get(current, ()))
        usage = Usage()
        if libproc.proc_pid_rusage(current, 0, ctypes.byref(usage)) == 0:
            result[current] = usage
    if pid not in result:
        raise SystemExit(f"Process {pid} exited or cannot be sampled")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int)
    parser.add_argument("--seconds", type=int, default=10)
    args = parser.parse_args()
    if args.seconds < 1 or args.pid <= 0:
        parser.error("pid and seconds must be positive")
    libproc = ctypes.CDLL("/usr/lib/libproc.dylib")
    clock = Timebase()
    ctypes.CDLL("/usr/lib/libSystem.B.dylib").mach_timebase_info(ctypes.byref(clock))
    start = time.monotonic_ns()
    before = snapshot(args.pid, libproc)
    root_start = before[args.pid].start
    cpu_ticks = [0, 0]
    memory = [[], []]
    process_counts = []
    for second in range(1, args.seconds + 1):
        time.sleep(max(0, (start + second * 1_000_000_000 - time.monotonic_ns()) / 1e9))
        now = snapshot(args.pid, libproc)
        if now[args.pid].start != root_start:
            raise SystemExit("The sampled pid has been reused")
        for pid, usage in now.items():
            prior = before.get(pid)
            if prior and prior.start == usage.start:
                delta = (usage.user - prior.user) + (usage.system - prior.system)
                cpu_ticks[1] += delta
                if pid == args.pid:
                    cpu_ticks[0] += delta
        memory[0].append(now[args.pid].footprint / 2**20)
        memory[1].append(sum(u.footprint for u in now.values()) / 2**20)
        process_counts.append(len(now))
        before = now
    elapsed = time.monotonic_ns() - start
    print(f"Wall time {elapsed / 1e9:.2f} s; sampled processes {min(process_counts)}–{max(process_counts)}")
    print("Scope      CPU (one core = 100%)   Physical footprint MiB (median / sampled peak)")
    for name, ticks, samples in zip(("App", "Tree"), cpu_ticks, memory):
        cpu = 100 * ticks * clock.numer / clock.denom / elapsed
        print(f"{name:8} {cpu:16.2f}% {statistics.median(samples):24.1f} / {max(samples):.1f}")


if __name__ == "__main__":
    main()
