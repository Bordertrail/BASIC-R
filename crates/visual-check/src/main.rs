//! Read-only, strict comparison of two directories of named window captures.
//! The caller must match theme, test data, locale and backing scale in advance.
//! This does not grant interaction or design approval, even for identical pixels.
use image::{ImageDecoder, ImageReader, RgbaImage};
use serde_json::{Value, json};
use std::{collections::BTreeSet, error::Error, fs, path::Path, process::ExitCode};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const TILE: u32 = 32;

fn names(dir: &Path) -> Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry
            .path()
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("png"))
        {
            continue;
        }
        if !entry.file_type()?.is_file() {
            return Err(format!("not a regular screenshot: {:?}", entry.path()).into());
        }
        names.insert(
            entry
                .file_name()
                .into_string()
                .map_err(|_| "invalid image name")?,
        );
    }
    Ok(names)
}
fn read(path: &Path) -> Result<(RgbaImage, Option<Vec<u8>>)> {
    let mut decoder = ImageReader::open(path)?.into_decoder()?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > 48_000_000 {
        return Err("image exceeds 48 megapixels".into());
    }
    let profile = decoder.icc_profile()?;
    let image = image::DynamicImage::from_decoder(decoder)?;
    if image.color().bits_per_pixel() > u16::from(image.color().channel_count()) * 8 {
        return Err("expected 8-bit capture".into());
    }
    Ok((image.into_rgba8(), profile))
}
fn difference(a: &RgbaImage, b: &RgbaImage) -> Value {
    let (w, h) = a.dimensions();
    if b.dimensions() != (w, h) {
        return json!({"status":"size-mismatch","reference":[w,h],"candidate":b.dimensions()});
    }
    let cols = w.div_ceil(TILE);
    let mut tiles = vec![0u32; (cols * h.div_ceil(TILE)) as usize];
    let (mut count, mut total, mut largest) = (0u64, 0u64, 0u8);
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (i, (left, right)) in a.pixels().zip(b.pixels()).enumerate() {
        if left == right {
            continue;
        }
        let (x, y) = (i as u32 % w, i as u32 / w);
        count += 1;
        tiles[((y / TILE) * cols + x / TILE) as usize] += 1;
        x0 = x0.min(x);
        x1 = x1.max(x + 1);
        y0 = y0.min(y);
        y1 = y1.max(y + 1);
        for (l, r) in left.0.iter().zip(right.0) {
            let d = l.abs_diff(r);
            largest = largest.max(d);
            total += u64::from(d);
        }
    }
    if count == 0 {
        return json!({"status":"same-pixels","size":[w,h]});
    }
    let mut peaks = tiles
        .iter()
        .enumerate()
        .filter(|(_, n)| **n != 0)
        .collect::<Vec<_>>();
    peaks.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
    let peaks = peaks
        .into_iter()
        .take(5)
        .map(|(i, n)| json!({"x":(i as u32%cols)*TILE,"y":(i as u32/cols)*TILE,"changed":n}))
        .collect::<Vec<_>>();
    let pixels = f64::from(w) * f64::from(h);
    json!({"status":"changed","size":[w,h],"changed":count,"fraction":count as f64/pixels,"max_channel_delta":largest,"rgba_mae":total as f64/(4.*pixels),"bounds_xywh":[x0,y0,x1-x0,y1-y0],"top_32px_tiles":peaks})
}
fn compare(reference: &Path, candidate: &Path) -> Result<Vec<Value>> {
    if reference.canonicalize()? == candidate.canonicalize()? {
        return Err("choose two distinct directories".into());
    }
    let left = names(reference)?;
    let right = names(candidate)?;
    let mut rows = Vec::new();
    for name in left.union(&right) {
        let mut row = if !left.contains(name) {
            json!({"status":"missing-reference"})
        } else if !right.contains(name) {
            json!({"status":"missing-candidate"})
        } else {
            match (read(&reference.join(name)), read(&candidate.join(name))) {
                (Ok((a, p)), Ok((b, q))) if p == q => difference(&a, &b),
                (Ok(_), Ok(_)) => json!({"status":"profile-mismatch"}),
                (Err(e), _) | (_, Err(e)) => json!({"status":"unreadable","reason":e.to_string()}),
            }
        };
        row["page"] = json!(name);
        rows.push(row);
    }
    if rows.is_empty() {
        return Err("no PNG captures".into());
    }
    Ok(rows)
}
fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [reference, candidate] = args.as_slice() else {
        eprintln!("usage: visual-check <reference-dir> <candidate-dir>");
        return ExitCode::from(2);
    };
    match compare(Path::new(reference), Path::new(candidate)) {
        Ok(rows) => {
            let different = rows.iter().any(|row| row["status"] != "same-pixels");
            println!("{}", json!(rows));
            ExitCode::from(u8::from(different))
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pixel_bounds_and_edge_tile() {
        let a = RgbaImage::new(35, 34);
        let mut b = a.clone();
        assert_eq!(difference(&a, &b)["status"], "same-pixels");
        b.put_pixel(34, 33, image::Rgba([1, 2, 3, 255]));
        let row = difference(&a, &b);
        assert_eq!(row["bounds_xywh"], json!([34, 33, 1, 1]));
        assert_eq!(row["top_32px_tiles"][0], json!({"x":32,"y":32,"changed":1}));
        assert_eq!(row["max_channel_delta"], 255);
        assert_eq!(
            difference(&a, &RgbaImage::new(34, 35))["status"],
            "size-mismatch"
        );
    }
    #[test]
    fn rejects_missing_empty_or_corrupt_pairs() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        assert!(compare(a.path(), b.path()).is_err());
        assert!(compare(a.path(), a.path()).is_err());
        for (dir, name) in [(&a, "a.png"), (&b, "b.png"), (&a, "c.png"), (&b, "c.png")] {
            RgbaImage::new(5, 3).save(dir.path().join(name)).unwrap();
        }
        let statuses = || {
            compare(a.path(), b.path())
                .unwrap()
                .into_iter()
                .map(|r| r["status"].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            statuses(),
            vec!["missing-candidate", "missing-reference", "same-pixels"]
        );
        fs::write(b.path().join("c.png"), b"partial").unwrap();
        assert_eq!(statuses()[2], "unreadable");
    }
}
