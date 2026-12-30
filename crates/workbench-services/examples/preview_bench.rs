//! Run with cargo run --locked --release -p workbench-services --example preview_bench.
//! Each measurement gets a fresh process. Fixture generation and WebKit
//! allocations are intentionally outside these service-layer measurements.
use flate2::{Compression, Crc, write::ZlibEncoder};
use std::{
    env, fs,
    io::{self, Cursor, Write},
    mem::MaybeUninit,
    path::Path,
    process::Command,
    sync::Arc,
    time::Instant,
};
use workbench_services::files::Document;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn png_chunk(out: &mut fs::File, kind: &[u8; 4], data: &[u8]) -> io::Result<()> {
    let mut crc = Crc::new();
    out.write_all(&(data.len() as u32).to_be_bytes())?;
    for bytes in [kind.as_slice(), data] {
        out.write_all(bytes)?;
        crc.update(bytes);
    }
    out.write_all(&crc.sum().to_be_bytes())
}

fn fixtures(root: &Path) -> Result<()> {
    let mut png = fs::File::create(root.join("raw.png"))?;
    png.write_all(b"\x89PNG\r\n\x1a\n")?;
    let side = 3000u32.to_be_bytes();
    png_chunk(
        &mut png,
        b"IHDR",
        &[&side[..], &side, &[8, 2, 0, 0, 0]].concat(),
    )?;
    let mut stream = ZlibEncoder::new(Vec::new(), Compression::none());
    let row = [0x81, 0x77, 0x11].repeat(3000);
    for _ in 0..3000 {
        stream.write_all(&[0])?;
        stream.write_all(&row)?;
    }
    png_chunk(&mut png, b"IDAT", &stream.finish()?)?;
    png_chunk(&mut png, b"IEND", &[])?;
    fs::write(
        root.join("grid.csv"),
        b"000001,000002,000003,000004,000005,000006,000007,000008,000009,000010\n".repeat(100_000),
    )?;
    fs::write(root.join("escape.csv"), vec![b'&'; 4 * 1024 * 1024])?;

    let mut template = ZipArchive::new(Cursor::new(include_bytes!("../tests/viewer/sales.xlsx")))?;
    let mut book = ZipWriter::new(fs::File::create(root.join("book.xlsx"))?);
    for i in 0..template.len() {
        let mut entry = template.by_index(i)?;
        book.start_file(entry.name(), SimpleFileOptions::default())?;
        if entry.name() != "xl/worksheets/sheet1.xml" {
            io::copy(&mut entry, &mut book)?;
            continue;
        }
        let mut xml = io::BufWriter::new(&mut book);
        xml.write_all(br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#)?;
        for n in 1..=20_000 {
            write!(xml, r#"<row r="{n}">"#)?;
            for col in 'A'..='J' {
                write!(xml, r#"<c r="{col}{n}"><v>{n}</v></c>"#)?;
            }
            xml.write_all(b"</row>")?;
        }
        xml.write_all(b"</sheetData></worksheet>")?;
        xml.flush()?;
    }
    book.finish()?;
    Ok(())
}

fn footprint() -> io::Result<u64> {
    let mut info = MaybeUninit::<libc::rusage_info_v2>::uninit();
    // SAFETY: the selected flavor writes one rusage_info_v2 on success.
    unsafe {
        if libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V2,
            info.as_mut_ptr().cast(),
        ) != 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(info.assume_init().ri_phys_footprint)
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Sample {
    file_bytes: usize,
    html_bytes: usize,
    open_us: u128,
    render_us: u128,
    initial_bytes: u64,
    rendered_bytes: u64,
    closed_bytes: u64,
}

fn sample(path: &Path) -> Result<Sample> {
    let root = path.parent().unwrap();
    let initial_bytes = footprint()?;
    let start = Instant::now();
    let doc = Document::open_for_view(root, Path::new(path.file_name().unwrap()))?;
    let open_us = start.elapsed().as_micros();
    let file_bytes = doc.bytes.len();
    let data = Arc::downgrade(&doc.bytes);
    let viewer = doc.viewer.as_ref().expect("expected preview");
    let model = Arc::downgrade(viewer);
    let start = Instant::now();
    let html = viewer.render(0, 0, false)?;
    let render_us = start.elapsed().as_micros();
    let rendered_bytes = footprint()?;
    let html_bytes = html.len();
    assert!(html_bytes < 2 * 1024 * 1024);
    assert!(doc.baseline().recheck(root)?.is_none());
    drop((doc, html));
    assert!(data.upgrade().is_none() && model.upgrade().is_none());
    Ok(Sample {
        file_bytes,
        html_bytes,
        open_us,
        render_us,
        initial_bytes,
        rendered_bytes,
        closed_bytes: footprint()?,
    })
}

fn main() -> Result<()> {
    if let Some(path) = env::args_os().nth(1) {
        println!("{}", serde_json::to_string(&sample(Path::new(&path))?)?);
        return Ok(());
    }
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    fixtures(&root)?;
    let mut report = std::collections::BTreeMap::new();
    for name in ["raw.png", "grid.csv", "escape.csv", "book.xlsx"] {
        let mut runs = Vec::new();
        for _ in 0..5 {
            let result = Command::new(env::current_exe()?)
                .arg(root.join(name))
                .output()?;
            if !result.status.success() {
                return Err(format!(
                    "{name} exited with {}: {}",
                    result.status,
                    String::from_utf8_lossy(&result.stderr)
                )
                .into());
            }
            runs.push(serde_json::from_slice::<Sample>(&result.stdout)?);
        }
        report.insert(name, runs);
    }
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
