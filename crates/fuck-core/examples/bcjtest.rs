fn main() {
    let p = std::env::args().nth(1).unwrap();
    let orig = std::fs::read(&p).unwrap();
    let mut d = orig.clone();
    fuck_core::bcj::x86_forward(&mut d);
    let fwd_eq = orig == d;
    fuck_core::bcj::x86_backward(&mut d);
    println!("orig len {}, forward changed={}, roundtrip ok={}", orig.len(), !fwd_eq, d == orig);
    if d != orig {
        for i in 0..orig.len() {
            if orig[i] != d[i] {
                println!("first diff at {:#x}: {:02x} vs {:02x}, ctx orig {:02x?}", i, orig[i], d[i], &orig[i.saturating_sub(4)..(i+6).min(orig.len())]);
                break;
            }
        }
    }
}
