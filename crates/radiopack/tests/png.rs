//! Logos written by a real encoder (Pillow: compressed, filtered rows,
//! RGBA and palette images).

use radiopack::logo::{decode_png, to_menu_size};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap()
}

#[test]
fn a_compressed_rgba_png_reads_and_scales() {
    let img = decode_png(&fixture("rgba.png")).unwrap();
    assert_eq!((img.width, img.height), (96, 64));
    assert_eq!(&img.pixels[0..4], &[200, 40, 40, 255]);
    assert_eq!(&img.pixels[95 * 4..96 * 4], &[40, 80, 200, 255]);
    let s = to_menu_size(&img);
    assert_eq!(&s.pixels[0..4], &[200, 40, 40, 255]);
    assert_eq!(&s.pixels[255 * 4..256 * 4], &[40, 80, 200, 255]);
}

#[test]
fn a_palette_png_reads() {
    let img = decode_png(&fixture("palette.png")).unwrap();
    assert_eq!((img.width, img.height), (96, 64));
    assert_eq!(&img.pixels[0..4], &[200, 40, 40, 255]);
}

#[test]
fn a_one_bit_grey_png_reads() {
    let img = decode_png(&fixture("grey1.png")).unwrap();
    assert_eq!((img.width, img.height), (96, 64));
    assert!(img.pixels.chunks_exact(4).all(|p| (p[0] == 0 || p[0] == 255) && p[0] == p[1] && p[3] == 255));
}
