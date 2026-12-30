use super::Format;
use crate::files::FileBytes;
use calamine::DataType;
mod table;
use std::sync::Arc;
use std::{
    fmt::Write,
    io::{self, Error},
};
pub use table::Sheet;

const GRID_LIMIT: usize = 1_000_000;
const TEXT_LIMIT: usize = 64 * 1024 * 1024;

#[derive(Debug)]
pub enum Viewer {
    Picture {
        mime: &'static str,
        bytes: Arc<FileBytes>,
        dimensions: String,
    },
    Table {
        sheets: Vec<Sheet>,
        csv: bool,
    },
}

fn column(mut i: usize) -> String {
    let mut label = String::new();
    loop {
        label.insert(0, (b'A' + (i % 26) as u8) as char);
        if i < 26 {
            return label;
        }
        i = i / 26 - 1;
    }
}

fn escape(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\0' => out.push('�'),
            _ => out.push(ch),
        }
    }
}

fn too_big() -> Error {
    Error::other("表格过大，预览最多支持 100 万个单元格、64 MiB 文本")
}
fn invalid_book() -> Error {
    Error::other("无法读取 Excel 文件，请检查格式或加密状态")
}

// Borrow shared-string cells directly from the workbook. Numeric/date
// formatting reuses one scratch allocation per pass instead of per cell.
fn cell<'a>(data: &'a impl DataType, text: &'a mut String) -> &'a str {
    if let Some(s) = data
        .get_string()
        .or_else(|| data.get_datetime_iso())
        .or_else(|| data.get_duration_iso())
    {
        return s;
    }
    if let Some(v) = data.get_bool() {
        return if v { "TRUE" } else { "FALSE" };
    }
    text.clear();
    if let Some(v) = data.get_int() {
        write!(text, "{v}").unwrap();
    } else if let Some(v) = data.get_float() {
        write!(text, "{v}").unwrap();
    } else if let Some(d) = data.get_datetime() {
        if d.is_datetime() {
            let (y, m, day, h, min, s, ms) = d.to_ymd_hms_milli();
            if d.as_f64() >= 1.0 {
                write!(text, "{y:04}-{m:02}-{day:02}").unwrap();
            }
            if text.is_empty() || (h, min, s, ms) != (0, 0, 0, 0) {
                if !text.is_empty() {
                    text.push(' ');
                }
                write!(text, "{h:02}:{min:02}:{s:02}").unwrap();
                if ms != 0 {
                    write!(text, ".{ms:03}").unwrap();
                }
            }
        } else {
            let seconds = (d.as_f64() * 86400.).round() as i64;
            write!(
                text,
                "{}:{:02}:{:02}",
                seconds / 3600,
                (seconds / 60).unsigned_abs() % 60,
                seconds.unsigned_abs() % 60
            )
            .unwrap();
        }
    } else if let Some(err) = data.get_error() {
        write!(text, "{err}").unwrap();
    }
    text
}

fn picture(bytes: Arc<FileBytes>) -> io::Result<Viewer> {
    unsafe extern "C" {
        fn wb_inspect_image(
            data: *const u8,
            len: usize,
            size: *mut i32,
            context: *mut std::ffi::c_void,
            copy: extern "C" fn(*mut std::ffi::c_void, *const u8, usize),
        ) -> i32;
    }
    extern "C" fn copy(context: *mut std::ffi::c_void, data: *const u8, len: usize) {
        // SAFETY: ImageIO owns the PNG until this synchronous call returns.
        unsafe {
            (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(data, len));
        }
    }
    let mut size = [0; 2];
    let mut png = Vec::<u8>::new();
    // SAFETY: all buffers live through the synchronous inspection and callback.
    let kind = unsafe {
        wb_inspect_image(
            bytes.as_ptr(),
            bytes.len(),
            size.as_mut_ptr(),
            std::ptr::from_mut(&mut png).cast(),
            copy,
        )
    };
    let (mime, data) = match kind {
        1 => ("image/png", Arc::new(png.into())),
        2 => ("image/jpeg", bytes),
        3 => ("image/png", bytes),
        4 => ("image/gif", bytes),
        5 => ("image/webp", bytes),
        _ => {
            return Err(Error::other(
                "无法预览图片，文件可能损坏、格式不支持或超过 6400 万像素",
            ));
        }
    };
    Ok(Viewer::Picture {
        mime,
        bytes: data,
        dimensions: format!("{} × {}", size[0], size[1]),
    })
}

impl Viewer {
    pub fn from_bytes(kind: Format, bytes: &[u8]) -> io::Result<Self> {
        Self::from_shared(kind, Arc::new(bytes.to_owned().into()))
    }
    pub(crate) fn from_shared(kind: Format, bytes: Arc<FileBytes>) -> io::Result<Self> {
        match kind {
            Format::Csv => table::csv(bytes),
            Format::Excel => {
                std::panic::catch_unwind(|| table::excel(bytes)).map_err(|_| invalid_book())?
            }
            Format::Image => picture(bytes),
            _ => Err(Error::other("文件格式不支持预览")),
        }
    }
    pub fn from_text(kind: Format, text: &str) -> io::Result<Self> {
        match kind {
            Format::Csv => table::csv(Arc::new(text.as_bytes().to_vec().into())),
            Format::Svg => {
                if roxmltree::Document::parse(text)
                    .is_ok_and(|d| d.root_element().tag_name().name() == "svg")
                {
                    Ok(Self::Picture {
                        mime: "image/svg+xml",
                        bytes: Arc::new(text.as_bytes().to_owned().into()),
                        dimensions: "SVG".into(),
                    })
                } else {
                    Err(Error::other("SVG 格式无效"))
                }
            }
            _ => Err(Error::other("文件格式不支持预览")),
        }
    }
    pub fn render(&self, sheet: usize, page: usize, english: bool) -> io::Result<String> {
        let mut out = String::from(include_str!("viewer.html"));
        match self {
            Self::Picture { .. } => {
                write!(
                    out,
                    r#"<main><img draggable="false" src="?wb-picture" alt="{}"></main>"#,
                    if english {
                        "Image unavailable"
                    } else {
                        "无法显示图片"
                    }
                )
                .unwrap();
            }
            Self::Table { sheets, .. } => {
                let current = sheets.get(sheet).ok_or_else(invalid_book)?;
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    current.render(&mut out, page, english)
                }))
                .map_err(|_| invalid_book())??;
            }
        }
        out.push_str("</body></html>");
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Document;
    use std::{fs, path::Path};

    fn csv(text: &str) -> io::Result<Viewer> {
        Viewer::from_text(Format::Csv, text)
    }
    fn excel(bytes: &[u8]) -> io::Result<Viewer> {
        Viewer::from_bytes(Format::Excel, bytes)
    }
    #[test]
    fn csv_quoted_lines_and_html_remain_literal() {
        let view =
            csv("\u{feff}名称,内容,空\r\n\"A,B\",\"字\"\"符\n换行\",\r\n<script>,&\n").unwrap();
        let html = view.render(0, 0, false).unwrap();
        for s in [
            "A,B",
            "字\"符\n换行",
            "&lt;script&gt;",
            "&amp;",
            "<td></td>",
        ] {
            assert!(html.contains(s), "{s}");
        }
        assert!(!html.contains("<script>"));
        assert_eq!(column(25), "Z");
        assert_eq!(column(26), "AA");
        assert_eq!(column(702), "AAA");
        let other = csv("sep=;\nA;B\n1;2").unwrap().render(0, 0, false).unwrap();
        assert!(other.contains("<td>A</td><td>B</td>"));
    }

    #[test]
    fn csv_page_boundary_and_empty() {
        let s = (0..2002)
            .map(|i| format!("第{i}行,数据\n"))
            .collect::<String>();
        let view = csv(&s).unwrap();
        let one = view.render(0, 0, false).unwrap();
        let two = view.render(0, 1, false).unwrap();
        assert!(one.contains("第1999行") && !one.contains("第2000行"));
        assert!(
            two.contains("第0行")
                && two.contains("第2000行")
                && two.contains("第2001行")
                && !two.contains("第1999行")
        );
        assert!(
            csv("")
                .unwrap()
                .render(0, 0, false)
                .unwrap()
                .contains("表格为空")
        );
    }

    #[test]
    fn excel_legacy_dates_sheets_and_values() {
        let v = excel(include_bytes!("../../tests/viewer/sales.xlsx")).unwrap();
        let Viewer::Table { sheets, .. } = &v else {
            panic!()
        };
        assert_eq!(
            sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["本月销售", "汇总"]
        );
        let html = v.render(0, 0, false).unwrap();
        for value in ["2026-12-23", "手冲咖啡", "&lt;新品&gt;", "26.5", "中文 😀"] {
            assert!(html.contains(value), "{value}");
        }
        assert!(!html.contains("库存充足"));
        let second = v.render(1, 0, false).unwrap();
        assert!(second.contains("库存充足") && second.contains("TRUE"));
        let xls = excel(include_bytes!("../../tests/viewer/legacy.xls"))
            .unwrap()
            .render(0, 0, false)
            .unwrap();
        assert!(xls.contains("咖啡") && xls.contains("128"));
    }

    #[test]
    fn real_images_and_svg() {
        for (bytes, width) in [
            (
                include_bytes!("../../tests/viewer/scene.png").as_slice(),
                800,
            ),
            (
                include_bytes!("../../tests/viewer/scene.jpg").as_slice(),
                200,
            ),
            (
                include_bytes!("../../tests/viewer/scene.gif").as_slice(),
                100,
            ),
            (
                include_bytes!("../../tests/viewer/scene.webp").as_slice(),
                100,
            ),
        ] {
            let view = picture(Arc::new(bytes.to_owned().into())).unwrap();
            let Viewer::Picture { dimensions, .. } = &view else {
                panic!()
            };
            assert_eq!(dimensions, &format!("{width} × {}", width / 2));
            assert!(
                view.render(0, 0, false)
                    .unwrap()
                    .contains("src=\"?wb-picture")
            );
        }
        let svg = Viewer::from_text(
            Format::Svg,
            "<svg xmlns='http://www.w3.org/2000/svg'><text>测试</text></svg>",
        )
        .unwrap();
        assert!(matches!(
            svg,
            Viewer::Picture {
                mime: "image/svg+xml",
                ..
            }
        ));
        assert!(Viewer::from_text(Format::Svg, "<html/>").is_err());
    }

    #[test]
    fn viewer_never_saves_binary_and_preserves_text_csv() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let file = Path::new("大写.XLSX");
        let bytes = include_bytes!("../../tests/viewer/sales.xlsx");
        fs::write(root.join(file), bytes)?;
        let doc = Document::open_for_view(&root, file)?;
        assert!(Document::read(&root, file).is_err());
        assert!(doc.viewer.is_some() && doc.save(&root, "").is_err());
        assert!(doc.save_copy(&root.join("副本.xlsx"), "").is_err());
        assert_eq!(fs::read(root.join(file))?, bytes);
        let file = Path::new("数据.csv");
        fs::write(root.join(file), "\u{feff}城市,数量\r\n上海,2\r\n")?;
        let doc = Document::open_for_view(&root, file)?;
        assert!(doc.viewer.is_none() && doc.bom && doc.crlf);
        doc.save(&root, "城市,数量\n杭州,3\n")?;
        assert_eq!(
            fs::read_to_string(root.join(file))?,
            "\u{feff}城市,数量\r\n杭州,3\r\n"
        );
        fs::write(root.join(file), encoding_rs::GBK.encode("中文,数据").0)?;
        let gbk = Document::open_for_view(&root, file)?;
        assert!(
            gbk.viewer
                .unwrap()
                .render(0, 0, false)
                .unwrap()
                .contains("中文")
        );
        Ok(())
    }

    #[test]
    fn invalid_and_oversize_are_errors() -> io::Result<()> {
        for kind in [Format::Image, Format::Excel] {
            assert!(Viewer::from_bytes(kind, b"not a file").is_err());
        }
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let file = Path::new("name.png");
        fs::File::create(root.join(file))?.set_len(33 * 1024 * 1024)?;
        assert!(Document::open_for_view(&root, file).is_err());
        Ok(())
    }
}
