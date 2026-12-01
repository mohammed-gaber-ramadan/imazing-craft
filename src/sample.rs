use image::{Rgb, RgbImage};
use std::{fs, path::Path};
/// Original procedural artwork, deliberately recognizable as sample illustrations.
pub fn create(root: &Path) -> Result<(), String> {
    for i in 0..18u32 {
        let folder = root.join(["Coast", "Highlands", "Dusk"][i as usize / 6]);
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let mut img = RgbImage::new(640, 480);
        let palettes = [
            ([168, 208, 209], [238, 211, 172], [24, 92, 101]),
            ([196, 205, 187], [245, 222, 169], [66, 96, 78]),
            ([201, 167, 157], [246, 210, 156], [89, 81, 111]),
        ];
        let (sky, sun, land) = palettes[i as usize / 6];
        for (x, y, pixel) in img.enumerate_pixels_mut() {
            let yf = y as f32 / 480.;
            let xf = x as f32 / 640.;
            let ridge =
                0.48 + 0.12 * (xf * 6. + i as f32 * 0.7).sin() + 0.10 * (xf * 13. + i as f32).sin();
            let foreground = 0.77 + 0.06 * (xf * 10. + i as f32).cos();
            let sx = 0.2 + (i % 6) as f32 * 0.10;
            let sy = 0.24;
            let c = if (xf - sx).powi(2) + (yf - sy).powi(2) < 0.004 {
                sun
            } else if yf > foreground {
                [land[0] / 2, land[1] / 2, land[2] / 2]
            } else if yf > ridge {
                land
            } else {
                std::array::from_fn(|k| (sky[k] as f32 * (1. - yf * 0.18) + 25. * yf) as u8)
            };
            let grain = ((x * 13 + y * 7 + i * 23) % 11) as i16 - 5;
            *pixel = Rgb(c.map(|v| (v as i16 + grain).clamp(0, 255) as u8));
        }
        img.save(folder.join(format!("SAMPLE_{:04}.png", i + 1)))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
