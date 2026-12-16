//! Writes signatures for targets of one build (`cargo run -p modsig --features make --example sigmake --release`).
//!
//! usage: sigmake <exe> <name>:<rva>:<f|g|v> ...   (f function, g global, v vtable)

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((exe, targets)) = args.split_first() else {
        eprintln!("usage: sigmake <exe> <name>:<rva>:<f|g|v> ...");
        std::process::exit(2);
    };
    let file = std::fs::read(exe).expect("read exe");
    let image = modsig::Image::from_file(&file).expect("map exe");
    let maker = modsig::make::Maker::new(&image);
    for t in targets {
        let mut parts = t.split(':');
        let (Some(name), Some(rva), Some(kind)) = (parts.next(), parts.next(), parts.next()) else {
            eprintln!("bad target {t}");
            continue;
        };
        let rva = u32::from_str_radix(rva.trim_start_matches("0x"), 16).expect("hex rva");
        let made = maker.make(rva, kind == "f", 2);
        println!("// {name} {rva:#x} ({kind}): {} signature(s)", made.len());
        for m in &made {
            println!("//   place {} fixed {} of {}", m.place, m.pattern.fixed(), m.pattern.len());
            println!("    {},", m.rust());
        }
    }
}
