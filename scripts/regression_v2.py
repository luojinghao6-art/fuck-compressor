"""Regression checks for bugs found by the 10 QA agents (run after fixes)."""
import os, sys, subprocess, tempfile, zipfile, tarfile, gzip, io, hashlib, shutil, time, struct

FUCK = sys.argv[1] if len(sys.argv) > 1 else r"D:\claude\fuck\target\release\fuck.exe"
THREE60 = r"D:\360解压\360zip\360zip.exe"
fails = []
def check(cond, msg):
    print(("  OK   " if cond else "  FAIL ") + msg)
    if not cond: fails.append(msg)
def run(*args, timeout=120, env=None, cwd=None):
    return subprocess.run([FUCK, *args], capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=timeout, env=env, cwd=cwd)

with tempfile.TemporaryDirectory() as td:
    # 1. large text: tgz + zip must be valid for Python
    print("[1] large text deflate/tgz/zip (3MB)")
    big = "".join(f"fn item_{i}() {{ let value_{i%977} = {(i*2654435761)%100000}; // comment {i%13}\n" for i in range(60000)).encode()
    p = os.path.join(td, "big.txt"); open(p, "wb").write(big)
    z = os.path.join(td, "big.zip"); r = run("c", p, "--format", "zip", "-o", z)
    ok = False
    try:
        with zipfile.ZipFile(z) as zf: ok = zf.testzip() is None and zf.read("big.txt") == big
    except Exception as e: print("   zipfile err:", e)
    check(ok, f"our zip readable by python zipfile ({os.path.getsize(z)} B)")
    t = os.path.join(td, "big.tgz"); r = run("c", p, "--format", "tgz", "-o", t)
    ok = False
    try:
        with tarfile.open(t, "r:gz") as tf:
            ok = tf.extractfile("big.txt").read() == big
    except Exception as e: print("   tarfile err:", e)
    check(ok, f"our tgz readable by python tarfile ({os.path.getsize(t)} B)")

    # 2. tar long path
    print("[2] tar long path >100")
    base = os.path.join(td, "lp"); deep = base
    for k in range(4): deep = os.path.join(deep, "d" * 35)
    os.makedirs(deep); open(os.path.join(deep, "file.txt"), "w").write("deep")
    tp = os.path.join(td, "long.tar"); r = run("c", base, "--format", "tar", "-o", tp)
    arcname = "lp/" + "/".join(["d"*35]*4) + "/file.txt"
    ok = False
    try:
        with tarfile.open(tp) as tf:
            names = tf.getnames(); ok = arcname in names and tf.extractfile(arcname).read() == b"deep"
    except Exception as e: print("   tarfile err:", e, r.stderr)
    check(ok, "long path member name correct")

    # 3. duplicate names
    print("[3] duplicate input names")
    for sub, txt in [("d1", "one"), ("d2", "two")]:
        os.makedirs(os.path.join(td, "dup", sub)); open(os.path.join(td, "dup", sub, "x.txt"), "w").write(txt)
    df = os.path.join(td, "dup.fuck")
    r = run("c", os.path.join(td, "dup", "d1", "x.txt"), os.path.join(td, "dup", "d2", "x.txt"), "-o", df)
    o = os.path.join(td, "dup_out"); r2 = run("x", df, "-C", o)
    x1 = open(os.path.join(o, "x.txt")).read(); x2 = open(os.path.join(o, "x (2).txt")).read()
    check(x1 == "one" and x2 == "two", f"both kept: {x1!r}, {x2!r}")

    # 4/5. header tampering: overflow + kdf DoS
    print("[4/5] malicious headers")
    src = os.path.join(td, "src"); os.makedirs(src); open(os.path.join(src, "a.txt"), "w").write("hello " * 2000)
    plain = os.path.join(td, "plain.fuck"); run("c", src, "-o", plain)
    data0 = bytearray(open(plain, "rb").read())
    BODY = 254; HL = 286
    def fixsha(b):
        b[BODY:HL] = hashlib.sha256(bytes(b[:BODY])).digest(); return b
    # overflow: set index_stored_len (offset 149) huge and payload_stored_len (206) to rest
    m = bytearray(data0); struct.pack_into("<Q", m, 149, 0xFFFFFFFFFFFFFFFF); fixsha(m)
    p = os.path.join(td, "ovf.fuck"); open(p, "wb").write(m)
    r = run("x", p, "-C", os.path.join(td, "ovf_out"))
    check(r.returncode == 1 and "panicked" not in r.stderr, f"header overflow rejected cleanly: {r.stderr.strip()[:70]}")
    # kdf DoS
    enc = os.path.join(td, "enc.fuck"); run("c", src, "-p", "pw", "-o", enc)
    m = bytearray(open(enc, "rb").read()); struct.pack_into("<I", m, 8, 0xFFFFFF00); fixsha(m)
    p = os.path.join(td, "kdf.fuck"); open(p, "wb").write(m)
    t0 = time.time(); r = run("t", p, "-p", "pw", timeout=30); dt = time.time() - t0
    check(r.returncode == 1 and dt < 5 and "panicked" not in r.stderr, f"kdf param DoS rejected in {dt:.2f}s: {r.stderr.strip()[:70]}")

    # 6. plain payload tamper at last byte detected
    print("[6] plain payload tamper")
    m = bytearray(data0); m[-1] ^= 1; p = os.path.join(td, "tam.fuck"); open(p, "wb").write(m)
    r = run("x", p, "-C", os.path.join(td, "tam_out"))
    check(r.returncode == 1, f"last-byte tamper rejected: {r.stderr.strip()[:70]}")

    # 7. zip bomb
    print("[7] zip bomb")
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as zf: zf.writestr("bomb.txt", b"\0" * (1024*1024*1024))
    zb = os.path.join(td, "bomb.zip"); open(zb, "wb").write(buf.getvalue())
    t0 = time.time(); r = run("x", zb, "-C", os.path.join(td, "bomb_out"), timeout=60); dt = time.time() - t0
    check(r.returncode == 1 and dt < 10, f"1GB bomb rejected in {dt:.2f}s: {r.stderr.strip()[:80]}")

    # 8. PAX chinese name from python tgz
    print("[8] pax chinese name")
    pt = os.path.join(td, "py.tgz")
    with tarfile.open(pt, "w:gz", format=tarfile.PAX_FORMAT) as tf:
        ti = tarfile.TarInfo("py/中文 名称.txt"); d = b"abc"; ti.size = 3; tf.addfile(ti, io.BytesIO(d))
    o = os.path.join(td, "pax_out"); r = run("x", pt, "-C", o)
    f = os.path.join(o, "py", "中文 名称.txt")
    check(r.returncode == 0 and os.path.exists(f) and open(f, "rb").read() == b"abc", f"pax utf8 name extracted: {r.stderr.strip()[:60]}")

    # 9. 360zip GBK names with 0x7075
    print("[9] 360zip GBK zip unicode path")
    if os.path.exists(THREE60):
        gbkdir = os.path.join(td, "gbk"); os.makedirs(gbkdir); open(os.path.join(gbkdir, "中文 文件.txt"), "w").write("gbkcontent")
        z360 = os.path.join(td, "z360.zip")
        try:
            subprocess.run([THREE60, "-ar", gbkdir, z360], timeout=30, capture_output=True)
            time.sleep(1)
            for _ in range(20):
                if os.path.exists(z360) and os.path.getsize(z360) > 0: break
                time.sleep(0.5)
            o = os.path.join(td, "z360_out"); r = run("x", z360, "-C", o)
            found = None
            for root, _, files in os.walk(o):
                for fn in files:
                    if fn.endswith(".txt") and "中文" in fn: found = os.path.join(root, fn)
            check(r.returncode == 0 and found is not None, f"360zip chinese name ok: {found}")
        except Exception as e:
            check(False, f"360zip test error {e}")
    else:
        print("  SKIP 360zip not present")

    # 10. CLI fixes
    print("[10] CLI fixes")
    dashfile = os.path.join(td, "-x.txt"); open(dashfile, "w").write("dash")
    r = run("c", "-o", "dash.fuck", "--", "-x.txt", env={**os.environ}, cwd=td)
    check(r.returncode == 0, f"-- separator works: {r.stderr.strip()[:60]}")
    r = run("c", src, "-l", "10", "-o", os.path.join(td, "l.fuck"))
    check(r.returncode != 0, "-l 10 rejected")
    r = run("x", plain, os.path.join(td, "extra_out"))
    check(r.returncode != 0, "extra positional rejected")
    r = run("x", plain, "-p", "abc", "-C", os.path.join(td, "pw_out"))
    check(r.returncode != 0, "-p on unencrypted .fuck rejected")
    zp = os.path.join(td, "x.zip"); run("c", src, "--format", "zip", "-o", zp)
    r = run("x", zp, "-p", "abc", "-C", os.path.join(td, "zp_out"))
    check(r.returncode != 0, "-p on zip rejected")

print()
print("FAILED:", len(fails)) if fails else print("ALL REGRESSION CHECKS PASSED")
sys.exit(1 if fails else 0)
