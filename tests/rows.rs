//! `read_image_rows` gives `read_image`'s bytes, in order, in runs of at most 16 rows.

use std::io::Cursor;

use image_webp::{DecodingError, UpsamplingMethod, WebPDecodeOptions, WebPDecoder};

fn decoder(bytes: &[u8], upsampling: UpsamplingMethod) -> WebPDecoder<Cursor<&[u8]>> {
    let mut options = WebPDecodeOptions::default();
    options.lossy_upsampling = upsampling;
    WebPDecoder::new_with_options(Cursor::new(bytes), options).unwrap()
}

fn rows_match(bytes: &[u8], upsampling: UpsamplingMethod) {
    let mut d = decoder(bytes, upsampling);
    let mut whole = vec![0; d.output_buffer_size().unwrap()];
    d.read_image(&mut whole).unwrap();

    let mut d = decoder(bytes, upsampling);
    let row = d.output_buffer_size().unwrap() / d.dimensions().1 as usize;
    let mut rows = Vec::new();
    d.read_image_rows(|y, strip| {
        assert_eq!(y as usize * row, rows.len());
        assert!(strip.len() % row == 0 && (1..=16).contains(&(strip.len() / row)));
        rows.extend_from_slice(strip);
    })
    .unwrap();
    assert!(rows == whole);
}

fn files() -> impl Iterator<Item = (String, Vec<u8>)> {
    ["gallery1", "gallery2", "regression", "animated"]
        .into_iter()
        .flat_map(|dir| std::fs::read_dir(format!("tests/images/{dir}")).unwrap())
        .map(|e| {
            let path = e.unwrap().path();
            (path.display().to_string(), std::fs::read(path).unwrap())
        })
}

#[test]
fn rows_are_read_image_in_runs() {
    let mut lossy = 0;
    for (_, bytes) in files() {
        let mut d = decoder(&bytes, UpsamplingMethod::Bilinear);
        if !d.is_lossy() || d.is_animated() {
            continue;
        }
        lossy += 1;
        for upsampling in [UpsamplingMethod::Bilinear, UpsamplingMethod::Simple] {
            rows_match(&bytes, upsampling);
        }
    }
    assert!(lossy >= 8);
}

#[test]
fn lossless_and_animated_images_are_refused() {
    for (_, bytes) in files() {
        let mut d = decoder(&bytes, UpsamplingMethod::Bilinear);
        if d.is_lossy() && !d.is_animated() {
            continue;
        }
        let result = d.read_image_rows(|_, _| panic!("no rows"));
        assert!(matches!(result, Err(DecodingError::UnsupportedFeature(_))));
    }
}

/// libwebp's encoder over the cases the row-wise decode treats apart: simple, normal and no loop
/// filter, sharpness, one to eight partitions, segments, sizes off the 16-pixel grid and of one
/// or two macroblock rows, and raw or compressed alpha with each filter.
#[test]
fn rows_match_over_encoder_settings() {
    let mut seed = 1u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let sizes = [(1, 1), (16, 16), (17, 33), (37, 53), (129, 40), (8, 300)];
    let mut cases = 0;
    for (i, &(w, h)) in sizes.iter().enumerate() {
        // Smooth gradients with noise: both flat and busy macroblocks.
        let rgba: Vec<u8> = (0..w * h)
            .flat_map(|p| {
                let (x, y) = (p % w, p / w);
                let n = noise();
                [
                    (x * 255 / w) as u8 ^ (n as u8 & 31),
                    (y * 255 / h) as u8,
                    (n >> 8) as u8,
                    if (x + y) % 7 == 0 {
                        0
                    } else {
                        (n >> 16) as u8 | 128
                    },
                ]
            })
            .collect();
        for settings in 0..16u32 {
            let mut config = webp::WebPConfig::new().unwrap();
            config.quality = [20.0, 75.0, 95.0][settings as usize % 3];
            config.filter_type = (settings & 1) as i32;
            config.filter_strength = [0, 30, 100][(settings as usize + i) % 3];
            config.filter_sharpness = (settings % 8) as i32;
            config.partitions = (settings % 4) as i32;
            config.segments = 1 + (settings % 4) as i32;
            config.autofilter = 0;
            config.alpha_compression = (settings >> 2 & 1) as i32;
            config.alpha_filtering = (settings % 3) as i32;
            let rgb: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
            let encoder = if settings % 2 == 0 {
                webp::Encoder::from_rgba(&rgba, w as u32, h as u32)
            } else {
                webp::Encoder::from_rgb(&rgb, w as u32, h as u32)
            };
            let bytes = encoder.encode_advanced(&config).unwrap().to_vec();
            for upsampling in [UpsamplingMethod::Bilinear, UpsamplingMethod::Simple] {
                rows_match(&bytes, upsampling);
            }
            cases += 1;
        }
    }
    assert_eq!(cases, sizes.len() * 16);
}
