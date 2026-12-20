"""Rewrite platform load commands of every Mach-O member inside an ar archive
(rustc staticlib built for aarch64-apple-ios) so Zig's macOS-target linker
accepts it: LC_VERSION_MIN_IPHONEOS -> LC_VERSION_MIN_MACOSX, and
LC_BUILD_VERSION platform -> macOS. All command sizes stay the same, so the
symbol table, long names and member offsets remain valid. The final executable
is patched back to iOS by patch_platform.py.

Usage: python patch_ar.py <in.a> <1=macOS|2=iOS> <out.a>
"""
import struct, sys

src, want, dst = sys.argv[1], int(sys.argv[2]), sys.argv[3]
d = bytearray(open(src, 'rb').read())
assert d[:8] == b'!<arch>\n', 'not an ar archive'

VMIN = {(2, 1): 0x24, (1, 2): 0x25}  # (from_platform, to_platform) -> LC_VERSION_MIN cmd
v120 = (12 << 16) | 0


def patch_macho(base):
    if struct.unpack_from('<I', d, base)[0] != 0xFEEDFACF:
        return 0
    ncmds = struct.unpack_from('<I', d, base + 16)[0]
    off, n = base + 32, 0
    for _ in range(ncmds):
        cmd, cs = struct.unpack_from('<II', d, off)
        if cmd == 0x32:  # LC_BUILD_VERSION
            cur = struct.unpack_from('<I', d, off + 8)[0]
            if cur != want:
                struct.pack_into('<I', d, off + 8, want)
                n += 1
        elif cmd in (0x24, 0x25):  # LC_VERSION_MIN_{MACOSX,IPHONEOS}
            cur = 1 if cmd == 0x24 else 2
            if cur != want:
                new = VMIN[(cur, want)]
                struct.pack_into('<II', d, off, new, 16)
                struct.pack_into('<II', d, off + 8, v120, v120)
                n += 1
        off += cs
    return n


p, members, patched, non_macho = 8, 0, 0, 0
while p + 60 <= len(d):
    hdr = d[p:p + 60]
    if hdr[58:60] != b'`\n':
        break
    name = hdr[0:16].decode('latin1').strip()
    size = int(hdr[48:58].decode('latin1').strip() or '0')
    body = p + 60
    skip = int(name[3:]) if name.startswith('#1/') else 0
    real = (d[body:body + skip].split(b'\0')[0] if skip else name.rstrip('/').encode()).decode('latin1')
    p = body + size + (size & 1)
    if real.startswith('__.SYMDEF') or real in ('/', '//'):
        continue
    members += 1
    if struct.unpack_from('<I', d, body + skip)[0] == 0xFEEDFACF:
        patched += patch_macho(body + skip)
    else:
        non_macho += 1

open(dst, 'wb').write(d)
print(f'members={members} patched_cmds={patched} non_macho={non_macho}')
