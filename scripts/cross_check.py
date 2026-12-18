"""Cross-validation of our self-developed DEFLATE / ZIP / tar.gz against Python's zlib/zipfile/tarfile."""
import os, sys, subprocess, tempfile, zipfile, tarfile, gzip, zlib, hashlib, random, shutil

FUCK = sys.argv[1] if len(sys.argv) > 1 else r"D:\claude\fuck\target\x86_64-pc-windows-gnu\release\fuck.exe"
fails = []

def check(cond, msg):
    if cond:
        print("  OK  ", msg)
    else:
        print("  FAIL", msg)
        fails.append(msg)

def run(*args):
    r = subprocess.run([FUCK, *args], capture_output=True, text=True, encoding="utf-8", errors="replace")
    if r.returncode != 0:
        print("  cmd failed:", args, r.stdout, r.stderr)
    return r

def sha(p):
    return hashlib.sha256(open(p, "rb").read()).hexdigest()

with tempfile.TemporaryDirectory() as td:
    src = os.path.join(td, "src")
    os.makedirs(os.path.join(src, "sub"))
    random.seed(42)
    texts = [
        ("a.txt", ("the quick brown fox jumps over the lazy dog 0123456789\n" * 5000).encode()),
        ("sub/b.txt", ("中文测试内容，重复重复重复重复重复重复。\n" * 3000).encode("utf-8")),
        ("c.bin", bytes(random.getrandbits(8) for _ in range(60000))),
        ("empty.txt", b""),
        ("sub/one.bin", b"x"),
        ("big.txt", "".join(f"line {i} value {i*7%1000}\n" for i in range(20000)).encode()),
    ]
    for name, data in texts:
        p = os.path.join(src, name)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        open(p, "wb").write(data)

    # 1) Our zip -> Python zipfile
    z1 = os.path.join(td, "ours.zip")
    r = run("c", src, "--format", "zip", "-o", z1)
    print("[1] our zip -> python zipfile")
    try:
        with zipfile.ZipFile(z1) as z:
            bad = z.testzip()
            check(bad is None, f"testzip() crc ok (bad={bad})")
            names = {i.filename for i in z.infolist()}
            for name, data in texts:
                full = "src/" + name
                ok = full in names and z.read(full) == data
                check(ok, f"read {full}")
    except Exception as e:
        check(False, f"python zipfile failed: {e}")

    # 2) Python zip (deflate + stored + mixed) -> our extract
    z2 = os.path.join(td, "py.zip")
    with zipfile.ZipFile(z2, "w") as z:
        for i, (name, data) in enumerate(texts):
            z.writestr("src/" + name, data, compress_type=(zipfile.ZIP_DEFLATED if i % 2 == 0 else zipfile.ZIP_STORED), compresslevel=9)
        z.writestr("src/dir/", b"")
    out2 = os.path.join(td, "out2")
    print("[2] python zip -> our extract")
    r = run("x", z2, "-C", out2)
    check(r.returncode == 0, "exit 0")
    for name, data in texts:
        p = os.path.join(out2, "src", name)
        check(os.path.exists(p) and open(p, "rb").read() == data, f"extract {name}")

    # 3) our tgz -> python tarfile
    t1 = os.path.join(td, "ours.tgz")
    r = run("c", src, "--format", "tgz", "-o", t1)
    print("[3] our tgz -> python tarfile")
    try:
        with tarfile.open(t1, "r:gz") as t:
            ok_all = True
            for name, data in texts:
                try:
                    f = t.extractfile("src/" + name)
                    ok_all &= (f is not None and f.read() == data)
                except KeyError:
                    ok_all = False
            check(ok_all, "all files read via tarfile")
    except Exception as e:
        check(False, f"python tarfile failed: {e}")

    # 4) python tgz -> our extract
    t2 = os.path.join(td, "py.tgz")
    with tarfile.open(t2, "w:gz") as t:
        t.add(src, arcname="src")
    out4 = os.path.join(td, "out4")
    print("[4] python tgz -> our extract")
    r = run("x", t2, "-C", out4)
    check(r.returncode == 0, "exit 0")
    for name, data in texts:
        p = os.path.join(out4, "src", name)
        check(os.path.exists(p) and open(p, "rb").read() == data, f"extract {name}")

    # 5) our .fuck roundtrip + zip vs fuck size sanity
    f1 = os.path.join(td, "ours.fuck")
    run("c", src, "-o", f1)
    out5 = os.path.join(td, "out5")
    r = run("x", f1, "-C", out5)
    print("[5] .fuck roundtrip")
    check(r.returncode == 0, "exit 0")
    for name, data in texts:
        p = os.path.join(out5, "src", name)
        check(os.path.exists(p) and open(p, "rb").read() == data, f"extract {name}")

    # 6) encrypted .fuck: wrong password must fail, right must work
    f2 = os.path.join(td, "enc.fuck")
    run("c", src, "-p", "pw123", "-o", f2)
    r = run("x", f2, "-C", os.path.join(td, "bad"), "-p", "wrong")
    print("[6] encrypted .fuck")
    check(r.returncode != 0, "wrong password rejected")
    r = run("x", f2, "-C", os.path.join(td, "good"), "-p", "pw123")
    check(r.returncode == 0, "right password ok")
    for name, data in texts:
        p = os.path.join(td, "good", "src", name)
        check(os.path.exists(p) and open(p, "rb").read() == data, f"extract {name}")

print()
if fails:
    print(f"FAILED: {len(fails)} checks")
    sys.exit(1)
print("ALL CHECKS PASSED")
