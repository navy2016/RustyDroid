#!/usr/bin/env python3
"""Private native CPU worker protocol v1. See ADR 004; no guest syscalls.

The Rust client embeds this script. Only stdin/stdout JSON-lines are protocol;
tracebacks and dependency errors go to stderr. Unicorn is an optional dependency.
"""
import json
import os
import struct
import sys
import time

MAX_MESSAGE = 64 * 1024 * 1024
MAX_MEMORY = 256 * 1024 * 1024
PAGE = 4096
STACK = 0x60000000
STACK_SIZE = 2 * 1024 * 1024
TRAPS = 0x70000000
TLS = 0x58000000
TLS_SIZE = 0x10000
STOP = TRAPS + 0x10000


# Wall-clock safety net for one JNI call, including every trap round-trip.
# The deterministic limit is the instruction fuel; this only bounds
# pathological slowness (the per-segment emu_start timeout and the 7 s
# per-message watchdog on the Rust side still apply).
try:
    CALL_SECS = min(max(float(os.environ.get('RD_NATIVE_CALL_SECS', '30')), 1.0), 120.0)
except ValueError:
    CALL_SECS = 30.0


# x86-64 legacy/REX prefixes that may precede a VEX (C4/C5) or EVEX (62) escape.
_X86_LEGACY_PREFIXES = frozenset((0x66, 0x67, 0xf0, 0xf2, 0xf3, 0x2e, 0x36, 0x3e, 0x26, 0x64, 0x65))


def x86_strip_prefixes(b):
    """Strip x86-64 legacy and REX prefixes (bounded to the 15-byte ISA limit).

    In 64-bit mode every byte in _X86_LEGACY_PREFIXES and 0x40..=0x4f is strictly
    a prefix byte, never a standalone opcode. Stripping them in a single pass
    defeats both standard and interleaved legacy+REX prefix smuggling.
    """
    i = 0
    limit = min(len(b), 15)
    while i < limit and (b[i] in _X86_LEGACY_PREFIXES or 0x40 <= b[i] <= 0x4f):
        i += 1
    return b[i:]


def x86_is_syscall_or_int(b):
    """True when an x86-64 instruction (with any legacy/REX prefixes) is SYSCALL, SYSENTER, or INT."""
    tail = x86_strip_prefixes(b)
    return tail[:2] in (b'\x0f\x05', b'\x0f\x34') or tail[:1] == b'\xcd'


def x86_vex_or_evex(b):
    """True when the instruction bytes start with a VEX (AVX) or EVEX encoding.

    In 64-bit mode C4/C5 are always VEX and 62 is always EVEX (BOUND is invalid),
    so no baseline (SSE2) instruction starts with these bytes after its prefixes.
    """
    tail = x86_strip_prefixes(b)
    return bool(tail) and tail[0] in (0xc4, 0xc5, 0x62)


def main():
    from unicorn import Uc, UcError, UC_ARCH_X86, UC_ARCH_ARM64, UC_ARCH_ARM, UC_MODE_64, UC_MODE_ARM, UC_PROT_NONE, UC_PROT_READ, UC_PROT_WRITE, UC_PROT_EXEC, UC_PROT_ALL, UC_HOOK_CODE, UC_HOOK_MEM_UNMAPPED, UC_HOOK_MEM_PROT
    from unicorn import UC_QUERY_TIMEOUT
    from unicorn.x86_const import UC_X86_REG_FS_BASE, UC_X86_REG_RIP, UC_X86_REG_RSP, UC_X86_REG_RAX, UC_X86_REG_RDI, UC_X86_REG_RSI, UC_X86_REG_RDX, UC_X86_REG_RCX, UC_X86_REG_R8, UC_X86_REG_R9, UC_X86_REG_XMM0
    from unicorn.arm64_const import UC_ARM64_REG_TPIDR_EL0, UC_ARM64_REG_PC, UC_ARM64_REG_SP, UC_ARM64_REG_X0, UC_ARM64_REG_X30, UC_ARM64_REG_Q0
    from unicorn.arm_const import UC_ARM_REG_C13_C0_3, UC_ARM_REG_PC, UC_ARM_REG_SP, UC_ARM_REG_R0, UC_ARM_REG_LR, UC_ARM_REG_C1_C0_2, UC_ARM_REG_FPEXC, UC_ARM_REG_CPSR
    uc = None
    abi = None
    mapped = 0
    event = None
    deadline = 0
    remaining = 0
    total = 0
    pc = sp = ret = 0
    regs = []
    fpregs = []
    fault = {}
    code_pages = {}
    segment_start = 0
    rx_start = rx_end = 0

    def send(value):
        sys.stdout.write(json.dumps(value, separators=(',', ':')) + '\n')
        sys.stdout.flush()

    def on_code(emu, address, size, _data):
        nonlocal event, remaining, total, rx_start, rx_end
        if remaining <= 0:
            event = {'event': 'error', 'code': 'NATIVE_FUEL', 'cause': 'native instruction limit reached'}
            emu.emu_stop()
            return
        remaining -= 1
        total += 1
        if address == STOP:
            event = {'event': 'return'}
            emu.emu_stop()
        elif TRAPS <= address < STOP:
            event = {'event': 'trap', 'slot': (address - TRAPS) // 16,
                     'args': [emu.reg_read(r) & 0xffffffffffffffff for r in regs],
                     'fp': [emu.reg_read(r) & 0xffffffffffffffff for r in fpregs],
                     'sp': emu.reg_read(sp)}
            emu.emu_stop()
        elif total % 1024 == 0 and time.monotonic() > deadline:
            event = {'event': 'error', 'code': 'NATIVE_FUEL', 'cause': 'native call deadline reached'}
            emu.emu_stop()
        else:
            # Fail closed on x86 SYSCALL/SYSENTER/int (with or without legacy/REX
            # prefixes), ARM SVC and AArch64 SVC.
            if abi == 'arm64-v8a':
                # 短段直接读取。长段只缓存当前不可写的 RX 区域内的整页，逐条检查 SVC。
                if total - segment_start == 128:
                    for lo, hi, perms in emu.mem_regions():
                        if lo <= address <= hi and perms == (UC_PROT_READ | UC_PROT_EXEC):
                            rx_start = (lo + PAGE - 1) & -PAGE
                            rx_end = (hi + 1) & -PAGE
                            break
                if size != 4 or address & 3:
                    event = {'event': 'error', 'code': 'NATIVE_FAULT', 'cause': 'invalid ARM64 instruction boundary'}
                    emu.emu_stop()
                    return
                if rx_start <= address < rx_end:
                    page = address & -PAGE
                    data = code_pages.get(page)
                    if data is None:
                        if len(code_pages) == 16:
                            code_pages.clear()
                        data = emu.mem_read(page, PAGE)
                        code_pages[page] = data
                    word = struct.unpack_from('<I', data, address - page)[0]
                else:
                    word = int.from_bytes(emu.mem_read(address, 4), 'little')
                blocked = (word & 0xffe0001f) == 0xd4000001
            else:
                b = bytes(emu.mem_read(address, size))
                blocked = x86_is_syscall_or_int(b) if abi == 'x86_64' else arm_svc(emu, b)
            if blocked:
                event = {'event': 'error', 'code': 'NOT_IMPLEMENTED', 'cause': 'guest syscall/SVC is not permitted'}
                emu.emu_stop()
            elif abi == 'x86_64' and x86_vex_or_evex(b):
                # Issue #400: Unicorn 2.1.4 mis-executes VEX/EVEX (AVX) scalar code
                # and leaves XMM state stale after a trap (floor(5.5)+0.25 gave 0.25).
                # A wrong result is worse than none: fail closed with a typed error.
                event = {'event': 'error', 'code': 'NOT_IMPLEMENTED', 'cause': 'guest AVX (VEX/EVEX) instruction is not supported by the native worker; build the library for the x86-64 baseline (issue #400)'}
                emu.emu_stop()

    def arm_svc(emu, b):
        # Thumb (CPSR.T): SVC is the 16-bit 0xDFxx. ARM: cond|1111|imm24 with
        # cond != 1111. Thumb-2 32-bit encodings must not be tested as ARM.
        if emu.reg_read(UC_ARM_REG_CPSR) & 0x20:
            return len(b) == 2 and b[1] == 0xdf
        return len(b) == 4 and b[3] & 0x0f == 0x0f and b[3] >> 4 != 0x0f

    def on_unmapped(emu, access, address, size, value, data):
        fault['address'] = address
        fault['pc'] = emu.reg_read(pc)
        return False

    def run(address):
        nonlocal event, segment_start, rx_start, rx_end
        event = None
        fault.clear()
        # 宿主的写入不受 Guest 页权限约束，不能跨 trap、resume 或下一次调用复用快照。
        code_pages.clear()
        rx_start = rx_end = 0
        segment_start = total
        started = time.monotonic()
        try:
            uc.emu_start(address, STOP + 4, timeout=5_000_000, count=max(1, remaining + 1))
        except UcError as exc:
            where = ' at pc=%#x addr=%#x' % (fault.get('pc', uc.reg_read(pc)), fault.get('address', 0)) if fault else ' at pc=%#x' % uc.reg_read(pc)
            return {'event': 'error', 'code': 'NATIVE_FAULT', 'cause': str(exc) + where, 'instructions': total}
        if event is None:
            reason = ('native segment timeout' if uc.query(UC_QUERY_TIMEOUT)
                      else 'native segment stopped without a return or trap')
            event = {'event': 'error', 'code': 'NATIVE_FUEL', 'cause': reason}
        if event.get('code') == 'NATIVE_FUEL':
            elapsed_ms = int((time.monotonic() - started) * 1000)
            event['cause'] += (f'; pc={uc.reg_read(pc):#x} segment_ms={elapsed_ms}'
                               f' segment_instructions={total - segment_start}'
                               f' call_instructions={total} remaining={remaining}')
        event['instructions'] = total
        if event['event'] == 'return':
            event['value'] = uc.reg_read(ret) & 0xffffffffffffffff
            if abi == 'armeabi-v7a':
                event['value'] |= uc.reg_read(regs[1]) << 32
            event['fp_value'] = (uc.reg_read(fpregs[0]) & 0xffffffffffffffff) if fpregs else event['value']
        return event

    while True:
        line = sys.stdin.buffer.readline(MAX_MESSAGE + 1)
        if not line:
            return
        if len(line) > MAX_MESSAGE:
            send({'event': 'error', 'code': 'LIMIT_EXCEEDED', 'cause': 'protocol message too large'})
            return
        try:
            q = json.loads(line)
            op = q['op']
            if op == 'init':
                abi = q['abi']
                if abi == 'x86_64':
                    uc = Uc(UC_ARCH_X86, UC_MODE_64)
                    pc, sp, ret = UC_X86_REG_RIP, UC_X86_REG_RSP, UC_X86_REG_RAX
                    regs = [UC_X86_REG_RDI, UC_X86_REG_RSI, UC_X86_REG_RDX, UC_X86_REG_RCX, UC_X86_REG_R8, UC_X86_REG_R9]
                    fpregs = [UC_X86_REG_XMM0 + i for i in range(8)]
                elif abi == 'arm64-v8a':
                    uc = Uc(UC_ARCH_ARM64, UC_MODE_ARM)
                    pc, sp, ret = UC_ARM64_REG_PC, UC_ARM64_REG_SP, UC_ARM64_REG_X0
                    regs = [UC_ARM64_REG_X0 + i for i in range(8)]
                    fpregs = [UC_ARM64_REG_Q0 + i for i in range(8)]
                elif abi == 'armeabi-v7a':
                    uc = Uc(UC_ARCH_ARM, UC_MODE_ARM)
                    uc.reg_write(UC_ARM_REG_C1_C0_2, uc.reg_read(UC_ARM_REG_C1_C0_2) | (0xf << 20))
                    uc.reg_write(UC_ARM_REG_FPEXC, 0x40000000)
                    pc, sp, ret = UC_ARM_REG_PC, UC_ARM_REG_SP, UC_ARM_REG_R0
                    regs = [UC_ARM_REG_R0 + i for i in range(4)]
                    fpregs = []
                else:
                    raise ValueError('unsupported ABI')
                uc.mem_map(STACK, STACK_SIZE, UC_PROT_READ | UC_PROT_WRITE)
                uc.mem_map(TRAPS, 0x11000, UC_PROT_READ | UC_PROT_EXEC)
                uc.mem_map(TLS, TLS_SIZE, UC_PROT_READ | UC_PROT_WRITE)
                tp = TLS + TLS_SIZE // 2
                # bionic stack-protector canary lives in TLS slot 5 (LP64: tp+0x28, LP32 ARM: tp+0x14).
                if abi == 'armeabi-v7a':
                    uc.mem_write(tp, (tp & 0xffffffff).to_bytes(4, 'little'))
                    uc.mem_write(tp + 0x14, (0x4b4d3921).to_bytes(4, 'little'))
                else:
                    uc.mem_write(tp, tp.to_bytes(8, 'little'))
                    uc.mem_write(tp + 0x28, (0x5244444e4b4d3921).to_bytes(8, 'little'))
                if abi == 'x86_64':
                    uc.reg_write(UC_X86_REG_FS_BASE, tp)
                elif abi == 'arm64-v8a':
                    uc.reg_write(UC_ARM64_REG_TPIDR_EL0, tp)
                else:
                    uc.reg_write(UC_ARM_REG_C13_C0_3, tp)
                mapped = STACK_SIZE + 0x11000 + TLS_SIZE
                uc.hook_add(UC_HOOK_MEM_UNMAPPED | UC_HOOK_MEM_PROT, on_unmapped)
                uc.hook_add(UC_HOOK_CODE, on_code)
                send({'event': 'ok', 'version': 1})
            elif op == 'map':
                n = q['size']
                if n < 0 or mapped + n > MAX_MEMORY:
                    send({'event': 'error', 'code': 'NATIVE_OOM', 'cause': 'native mapped-memory budget exceeded'})
                    continue
                perms = q.get('perms', UC_PROT_READ | UC_PROT_WRITE)
                if not isinstance(perms, int) or perms < UC_PROT_NONE or perms > UC_PROT_ALL:
                    raise ValueError('invalid memory permissions')
                uc.mem_map(q['address'], n, perms)
                mapped += n
                send({'event': 'ok'})
            elif op == 'protect':
                n = q['size']
                perms = q['perms']
                if n < 0 or not isinstance(perms, int) or perms < UC_PROT_NONE or perms > UC_PROT_ALL:
                    raise ValueError('invalid protect parameters')
                uc.mem_protect(q['address'], n, perms)
                send({'event': 'ok'})
            elif op == 'unmap':
                n = q['size']
                if n < 0:
                    raise ValueError('invalid unmap size')
                uc.mem_unmap(q['address'], n)
                mapped = max(0, mapped - n)
                send({'event': 'ok'})
            elif op == 'write':
                uc.mem_write(q['address'], bytes.fromhex(q['hex']))
                send({'event': 'ok'})
            elif op == 'read':
                n = q['size']
                if n < 0 or n > 16 * 1024 * 1024:
                    raise ValueError('read exceeds limit')
                send({'event': 'ok', 'hex': bytes(uc.mem_read(q['address'], n)).hex()})
            elif op == 'call':
                remaining = min(q.get('fuel', 1000000), 20000000)
                total = 0
                deadline = time.monotonic() + CALL_SECS
                stack = STACK + STACK_SIZE - 256
                for r in regs + fpregs:
                    uc.reg_write(r, 0)
                ints = floats = 0
                spilled = []
                for a in q['args']:
                    kind, value = a['kind'], a['bits']
                    if fpregs and kind in ('F', 'D'):
                        if floats < len(fpregs):
                            uc.reg_write(fpregs[floats], value)
                            floats += 1
                        else:
                            spilled.append(value)
                    elif abi == 'armeabi-v7a' and kind in ('J', 'D'):
                        ints = (ints + 1) & ~1
                        if ints + 1 < len(regs):
                            uc.reg_write(regs[ints], value & 0xffffffff)
                            uc.reg_write(regs[ints + 1], value >> 32)
                            ints += 2
                        else:
                            if len(spilled) % 2:
                                spilled.append(0)
                            spilled.extend([value & 0xffffffff, value >> 32])
                            ints = len(regs)
                    elif ints < len(regs):
                        uc.reg_write(regs[ints], value & (0xffffffff if abi == 'armeabi-v7a' else 0xffffffffffffffff))
                        ints += 1
                    else:
                        spilled.append(value)
                word = 4 if abi == 'armeabi-v7a' else 8
                stack -= ((len(spilled) * word + 15) // 16) * 16
                for i, v in enumerate(spilled):
                    uc.mem_write(stack + i * word, (v & ((1 << (word * 8)) - 1)).to_bytes(word, 'little'))
                if abi == 'x86_64':
                    stack -= 8
                    uc.mem_write(stack, STOP.to_bytes(8, 'little'))
                elif abi == 'arm64-v8a':
                    uc.reg_write(UC_ARM64_REG_X30, STOP)
                else:
                    uc.reg_write(UC_ARM_REG_LR, STOP)
                uc.reg_write(sp, stack)
                send(run(q['address']))
            elif op == 'resume':
                value = q.get('value', 0)
                uc.reg_write(ret, value & (0xffffffff if abi == 'armeabi-v7a' else 0xffffffffffffffff))
                if abi == 'armeabi-v7a':
                    uc.reg_write(regs[1], value >> 32)
                if 'fp_value' in q and fpregs:
                    uc.reg_write(fpregs[0], q['fp_value'])
                if abi == 'x86_64':
                    stack = uc.reg_read(sp)
                    address = int.from_bytes(uc.mem_read(stack, 8), 'little')
                    uc.reg_write(sp, stack + 8)
                elif abi == 'arm64-v8a':
                    address = uc.reg_read(UC_ARM64_REG_X30)
                else:
                    address = uc.reg_read(UC_ARM_REG_LR)
                send(run(address))
            elif op == 'quit':
                send({'event': 'ok'})
                return
            else:
                raise ValueError('unknown protocol operation')
        except Exception as exc:
            send({'event': 'error', 'code': 'NATIVE_FAULT', 'cause': str(exc)})


if __name__ == '__main__':
    try:
        main()
    except ImportError as exc:
        sys.stderr.write('Native worker dependency missing: install unicorn==2.1.4: ' + str(exc) + '\n')
        sys.exit(2)
