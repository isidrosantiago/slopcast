//! Checks against the owner's exe on disk, read only (MODSIG_EXE names
//! another; skipped when the file is absent). Build 1794606036 is the only
//! build on this PC: these tests prove the list reproduces its RVAs and that
//! every signature is unique in it, not that another build resolves.

use modsig::resolve::{How, Miss, Pick, Scope, resolve};
use modsig::table::ENTRIES;
use modsig::{Image, natives::Natives, pattern::Pattern};

fn exe() -> Option<Vec<u8>> {
    let path = std::env::var("MODSIG_EXE").unwrap_or_else(|_| r"E:\crash\game\game_scarlett_master.exe".into());
    match std::fs::read(&path) {
        Ok(b) => Some(b),
        Err(e) => {
            eprintln!("skipped: {path}: {e}");
            None
        }
    }
}

#[test]
fn every_entry_resolves_to_its_old_rva() {
    let Some(file) = exe() else { return };
    let image = Image::from_file(&file).unwrap();
    assert_eq!(image.timestamp, 1_794_606_036, "these RVAs are build 1794606036's");
    let report = modsig::resolve_all(&image);
    let table = report.table();
    if let Ok(path) = std::env::var("MODSIG_REPORT") {
        std::fs::write(path, &table).unwrap();
    }
    println!("{table}");
    let bad: Vec<String> = report
        .entries
        .iter()
        .filter(|r| r.result != Ok(r.entry.legacy))
        .map(|r| format!("{} {:#x} -> {:?}", r.entry.name, r.entry.legacy, r.result))
        .collect();
    assert!(bad.is_empty(), "entries that do not give their old RVA:\n{}", bad.join("\n"));
    assert!(report.handlers > 6_000, "handler scan found {}", report.handlers);
}

#[test]
fn every_signature_alone_matches_once_and_agrees() {
    let Some(file) = exe() else { return };
    let image = Image::from_file(&file).unwrap();
    let natives = Natives::scan(&image);
    let mut problems = Vec::new();
    let mut count = 0;
    for e in ENTRIES {
        let How::Sigs(sigs) = e.how else { continue };
        for (i, sig) in sigs.iter().enumerate() {
            count += 1;
            let p = Pattern::parse(sig.pattern).unwrap();
            let ranges: Vec<(u32, u32)> = match sig.scope {
                Scope::Code => image.code_ranges(),
                Scope::Native(id) => {
                    let h = natives.handler(id).unwrap();
                    vec![(h, image.function_end(h))]
                }
                Scope::Entry(_) => continue,
            };
            let mut hits = Vec::new();
            for (s, end) in ranges {
                let end = (end as usize + p.len()).min(image.bytes().len());
                hits.extend(p.find(&image.bytes()[s as usize..end], 3).into_iter().map(|h| s + h as u32));
            }
            if hits.len() != 1 {
                problems.push(format!("{} sig {i}: {} matches", e.name, hits.len()));
                continue;
            }
            let m = hits[0];
            let got = match sig.pick {
                Pick::At(o) => m + o,
                Pick::Rel { disp, end } => (i64::from(m + end) + i64::from(image.i32_at(m + disp).unwrap())) as u32,
            };
            if got != e.legacy {
                problems.push(format!("{} sig {i}: gives {got:#x}, not {:#x}", e.name, e.legacy));
            }
            if p.fixed() < 8 {
                problems.push(format!("{} sig {i}: only {} fixed bytes", e.name, p.fixed()));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    println!("{count} signatures: each matches once and gives its entry's old RVA");
}

#[test]
fn natives_match_the_earlier_scan() {
    let Some(file) = exe() else { return };
    let image = Image::from_file(&file).unwrap();
    let natives = Natives::scan(&image);
    let unique = natives.by_id.values().filter(|v| v.len() == 1).count();
    let shared = natives.by_id.values().filter(|v| v.len() > 1).count();
    println!("{} ids: {unique} with one handler, {shared} with more", natives.len());
    // An earlier scan of build 1794606036 found 6,820.
    assert!(natives.by_id.values().map(Vec::len).sum::<usize>() >= 6_820);
}
