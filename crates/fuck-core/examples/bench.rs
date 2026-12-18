use std::time::Instant;
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().cloned().unwrap_or_default();
    for path in &args[1..] {
        let data = std::fs::read(path).unwrap();
        if mode == "fcm" || mode == "both" {
            let t = Instant::now();
            let c = fuck_core::fcm::compress(&data);
            let ct = t.elapsed().as_secs_f64();
            let t2 = Instant::now();
            let d = fuck_core::fcm::decompress(&c, u64::MAX).unwrap();
            let dt = t2.elapsed().as_secs_f64();
            assert!(d == data, "fcm roundtrip mismatch on {}", path);
            println!("{:<40} raw={:>10} fcm={:>10} ratio={:.4} comp={:.2}s ({:.2} MB/s) dec={:.2}s ({:.2} MB/s)", path, data.len(), c.len(), c.len() as f64 / data.len() as f64, ct, data.len() as f64 / 1e6 / ct, dt, data.len() as f64 / 1e6 / dt);
        }
        if mode == "lzc" || mode == "both" {
            let t = Instant::now();
            let c = fuck_core::lzc::compress(&data, 9);
            let ct = t.elapsed().as_secs_f64();
            let d = fuck_core::lzc::decompress(&c, u64::MAX).unwrap();
            assert!(d == data);
            println!("{:<40} raw={:>10} lzc={:>10} ratio={:.4} comp={:.2}s ({:.2} MB/s)", path, data.len(), c.len(), c.len() as f64 / data.len() as f64, ct, data.len() as f64 / 1e6 / ct);
        }
    }
}
