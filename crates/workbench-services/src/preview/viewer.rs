use super::Format;
use base64::prelude::{BASE64_STANDARD, Engine as _};
use calamine::{Data, Reader, SheetType, SheetVisible, Xls, Xlsx};
use std::{
    fmt::Write,
    io::{self, Cursor, Error},
};

const GRID_LIMIT: usize = 1_000_000;
const TEXT_LIMIT: usize = 64 * 1024 * 1024;

#[derive(Debug)]
pub enum Viewer {
    Picture { uri: String, dimensions: String },
    Table { sheets: Vec<Sheet>, csv: bool },
}

#[derive(Debug, Default)]
pub struct Sheet {
    pub name: String,
    rows: Vec<Vec<String>>,
    pub columns: usize,
}
impl Sheet {
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }
    pub fn page_size(&self) -> usize {
        (24_000 / self.columns.max(1)).clamp(1, 2000)
    }
    pub fn pages(&self) -> usize {
        self.rows.len().div_ceil(self.page_size()).max(1)
    }
    fn render(&self, out: &mut String, page: usize, csv: bool, english: bool) {
        if self.rows.is_empty() {
            out.push_str(if english {
                "<p>Empty table</p>"
            } else {
                "<p>表格为空</p>"
            });
            return;
        }
        let start = page.min(self.pages() - 1) * self.page_size();
        out.push_str("<table><thead><tr><th></th>");
        for col in 0..self.columns {
            write!(out, "<th>{}</th>", column(col)).unwrap();
        }
        out.push_str("</tr>");
        let row = |out: &mut String, index: usize| {
            write!(out, "<tr><th>{}</th>", index + 1).unwrap();
            let values = &self.rows[index];
            for col in 0..self.columns {
                let text = values.get(col).map(String::as_str).unwrap_or("");
                out.push_str(if !text.is_empty() && text.parse::<f64>().is_ok() {
                    "<td class=num>"
                } else {
                    "<td>"
                });
                escape(out, text);
                out.push_str("</td>");
            }
            out.push_str("</tr>");
        };
        if csv {
            row(out, 0);
        }
        out.push_str("</thead><tbody>");
        for index in start.max(usize::from(csv))..(start + self.page_size()).min(self.rows.len()) {
            row(out, index);
        }
        out.push_str("</tbody></table>");
    }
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

fn csv(source: &str) -> io::Result<Viewer> {
    let source = source.trim_start_matches('\u{feff}');
    let (delim, contents) = match source.split_once('\n') {
        Some((line, rest))
            if line.trim_end().len() == 5
                && line
                    .get(..4)
                    .is_some_and(|s| s.eq_ignore_ascii_case("sep=")) =>
        {
            (line.as_bytes()[4], rest)
        }
        _ => (b',', source),
    };
    let mut parser = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delim)
        .from_reader(contents.as_bytes());
    let mut sheet = Sheet::default();
    for record in parser.records() {
        let record = record.map_err(|_| Error::other("无法解析 CSV 文件"))?;
        sheet.columns = sheet.columns.max(record.len());
        if sheet.columns > 16384 || sheet.columns * (sheet.rows.len() + 1) > GRID_LIMIT {
            return Err(too_big());
        }
        sheet.rows.push(record.iter().map(String::from).collect());
    }
    Ok(Viewer::Table {
        sheets: vec![sheet],
        csv: true,
    })
}

fn cell(data: &Data) -> String {
    match data {
        Data::DateTime(d) if d.is_datetime() => {
            let (y, m, day, h, min, s, ms) = d.to_ymd_hms_milli();
            let mut text = String::new();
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
            text
        }
        Data::DateTime(d) => {
            let seconds = (d.as_f64() * 86400.).round() as i64;
            format!(
                "{}:{:02}:{:02}",
                seconds / 3600,
                (seconds / 60).unsigned_abs() % 60,
                seconds.unsigned_abs() % 60
            )
        }
        Data::Bool(v) => if *v { "TRUE" } else { "FALSE" }.into(),
        _ => data.to_string(),
    }
}

#[derive(Default)]
struct Budget {
    cells: usize,
    bytes: usize,
}
impl Budget {
    fn put(&mut self, sheet: &mut Sheet, r: usize, c: usize, value: &Data) -> io::Result<()> {
        if matches!(value, Data::Empty) {
            return Ok(());
        }
        let columns = sheet.columns.max(c + 1);
        let rows = sheet.rows.len().max(r + 1);
        if columns > 16384 || rows > GRID_LIMIT {
            return Err(too_big());
        }
        self.cells += columns * rows - sheet.columns * sheet.rows.len();
        if self.cells > GRID_LIMIT {
            return Err(too_big());
        }
        let text = cell(value);
        self.bytes += text.len();
        if self.bytes > TEXT_LIMIT {
            return Err(too_big());
        }
        sheet.columns = columns;
        sheet.rows.resize_with(rows, Vec::new);
        let line = &mut sheet.rows[r];
        if line.len() <= c {
            line.resize_with(c + 1, String::new);
        }
        line[c] = text;
        Ok(())
    }
}

fn visible(meta: &[calamine::Sheet]) -> io::Result<Vec<Sheet>> {
    let sheets: Vec<_> = meta
        .iter()
        .filter(|s| s.typ == SheetType::WorkSheet && s.visible == SheetVisible::Visible)
        .map(|s| Sheet {
            name: s.name.clone(),
            ..Default::default()
        })
        .collect();
    if sheets.is_empty() {
        return Err(Error::other("没有可见的工作表"));
    }
    if sheets.len() > 256 {
        return Err(Error::other("工作表过多，最多支持 256 张"));
    }
    Ok(sheets)
}

fn excel(bytes: &[u8]) -> io::Result<Viewer> {
    let mut budget = Budget::default();
    let sheets = if bytes.starts_with(b"PK") {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid_book())?;
        if zip.len() > 8192 {
            return Err(too_big());
        }
        let mut expanded = 0u64;
        for index in 0..zip.len() {
            let part = zip.by_index_raw(index).map_err(|_| invalid_book())?;
            expanded = expanded.saturating_add(part.size());
            if expanded > 128 * 1024 * 1024 {
                return Err(Error::other("Excel 解压后超过 128 MiB"));
            }
        }
        drop(zip);
        let mut book = Xlsx::new(Cursor::new(bytes)).map_err(|_| invalid_book())?;
        let mut sheets = visible(book.sheets_metadata())?;
        for sheet in &mut sheets {
            // Stream cell positions, never allocate from an untrusted dimension tag.
            let mut reader = book
                .worksheet_cells_reader(&sheet.name)
                .map_err(|_| invalid_book())?;
            while let Some(item) = reader.next_cell().map_err(|_| invalid_book())? {
                let (r, c) = item.get_position();
                budget.put(
                    sheet,
                    r as usize,
                    c as usize,
                    &Data::from(item.get_value().clone()),
                )?;
            }
        }
        sheets
    } else if bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]) {
        let mut book = Xls::new(Cursor::new(bytes)).map_err(|_| invalid_book())?;
        let mut sheets = visible(book.sheets_metadata())?;
        for sheet in &mut sheets {
            let range = book
                .worksheet_range(&sheet.name)
                .map_err(|_| invalid_book())?;
            let (top, left) = range.start().unwrap_or_default();
            for (r, c, value) in range.used_cells() {
                budget.put(sheet, top as usize + r, left as usize + c, value)?;
            }
        }
        sheets
    } else {
        return Err(invalid_book());
    };
    Ok(Viewer::Table { sheets, csv: false })
}

fn picture(bytes: &[u8]) -> io::Result<Viewer> {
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
        1 => ("png", png.as_slice()),
        2 => ("jpeg", bytes),
        3 => ("png", bytes),
        4 => ("gif", bytes),
        5 => ("webp", bytes),
        _ => {
            return Err(Error::other(
                "无法预览图片，文件可能损坏、格式不支持或超过 6400 万像素",
            ));
        }
    };
    Ok(Viewer::Picture {
        uri: format!("data:image/{mime};base64,{}", BASE64_STANDARD.encode(data)),
        dimensions: format!("{} × {}", size[0], size[1]),
    })
}

impl Viewer {
    pub fn from_bytes(kind: Format, bytes: &[u8]) -> io::Result<Self> {
        match kind {
            Format::Csv => {
                let decoder = if std::str::from_utf8(bytes).is_ok() {
                    encoding_rs::UTF_8
                } else {
                    encoding_rs::GB18030
                };
                let (text, _, error) = decoder.decode(bytes);
                if error || text.contains('\0') {
                    return Err(Error::other("无法识别 CSV 编码"));
                }
                csv(&text)
            }
            Format::Excel => {
                std::panic::catch_unwind(|| excel(bytes)).map_err(|_| invalid_book())?
            }
            Format::Image => picture(bytes),
            _ => Err(Error::other("文件格式不支持预览")),
        }
    }
    pub fn from_text(kind: Format, text: &str) -> io::Result<Self> {
        match kind {
            Format::Csv => csv(text),
            Format::Svg => {
                if roxmltree::Document::parse(text)
                    .is_ok_and(|d| d.root_element().tag_name().name() == "svg")
                {
                    Ok(Self::Picture {
                        uri: format!("data:image/svg+xml;base64,{}", BASE64_STANDARD.encode(text)),
                        dimensions: "SVG".into(),
                    })
                } else {
                    Err(Error::other("SVG 格式无效"))
                }
            }
            _ => Err(Error::other("文件格式不支持预览")),
        }
    }
    pub fn render(&self, sheet: usize, page: usize, english: bool) -> String {
        let mut out = String::from(include_str!("viewer.html"));
        match self {
            Self::Picture { uri, .. } => {
                write!(
                    out,
                    r#"<main><img draggable="false" src="{uri}" alt="{}"></main>"#,
                    if english {
                        "Image unavailable"
                    } else {
                        "无法显示图片"
                    }
                )
                .unwrap();
            }
            Self::Table { sheets, csv } => {
                sheets[sheet.min(sheets.len() - 1)].render(&mut out, page, *csv, english)
            }
        }
        out.push_str("</body></html>");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Document;
    use std::{fs, path::Path};

    #[test]
    fn csv_quoted_lines_and_html_remain_literal() {
        let view =
            csv("\u{feff}名称,内容,空\r\n\"A,B\",\"字\"\"符\n换行\",\r\n<script>,&\n").unwrap();
        let html = view.render(0, 0, false);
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
        let other = csv("sep=;\nA;B\n1;2").unwrap().render(0, 0, false);
        assert!(other.contains("<td>A</td><td>B</td>"));
    }

    #[test]
    fn csv_page_boundary_and_empty() {
        let s = (0..2002)
            .map(|i| format!("第{i}行,数据\n"))
            .collect::<String>();
        let view = csv(&s).unwrap();
        let one = view.render(0, 0, false);
        let two = view.render(0, 1, false);
        assert!(one.contains("第1999行") && !one.contains("第2000行"));
        assert!(
            two.contains("第0行")
                && two.contains("第2000行")
                && two.contains("第2001行")
                && !two.contains("第1999行")
        );
        assert!(csv("").unwrap().render(0, 0, false).contains("表格为空"));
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
        let html = v.render(0, 0, false);
        for value in ["2026-12-23", "手冲咖啡", "&lt;新品&gt;", "26.5", "中文 😀"] {
            assert!(html.contains(value), "{value}");
        }
        assert!(!html.contains("库存充足"));
        let second = v.render(1, 0, false);
        assert!(second.contains("库存充足") && second.contains("TRUE"));
        let xls = excel(include_bytes!("../../tests/viewer/legacy.xls"))
            .unwrap()
            .render(0, 0, false);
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
            let view = picture(bytes).unwrap();
            let Viewer::Picture { dimensions, .. } = &view else {
                panic!()
            };
            assert_eq!(dimensions, &format!("{width} × {}", width / 2));
            assert!(view.render(0, 0, false).contains("src=\"data:image/"));
        }
        let svg = Viewer::from_text(
            Format::Svg,
            "<svg xmlns='http://www.w3.org/2000/svg'><text>测试</text></svg>",
        )
        .unwrap();
        assert!(svg.render(0, 0, false).contains("image/svg+xml;base64"));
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
        assert!(gbk.viewer.unwrap().render(0, 0, false).contains("中文"));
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
        assert!(
            Budget::default()
                .put(&mut Sheet::default(), 1000000, 3, &Data::Int(1))
                .is_err()
        );
        Ok(())
    }
}
