use engine::*;
use std::sync::Arc;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let t = load(a[1].as_ref()).expect("load");
    println!("{} Hz {:.3}s title {:?} artist {:?} cover {:?}", t.rate, t.seconds(), t.tags.title, t.tags.artist, t.tags.cover.as_ref().map(|c| c.1.len()));
    let p: Params = serde_json::from_str(&a[3]).unwrap();
    let j = export::Job { mp3: true, wav: true, mp3_kbps: 320, wav_bits: 24, dir: (&a[2]).into() };
    let s = std::time::Instant::now();
    let f = export::export(&Arc::new(t), p, &j, &Default::default()).unwrap();
    println!("{f:?} in {:?}", s.elapsed());
}
