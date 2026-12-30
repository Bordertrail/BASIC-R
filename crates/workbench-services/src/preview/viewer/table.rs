//! Keep immutable file bytes and page boundaries. A CSV never needs one
//! String per cell. A workbook retains at most one compact, bounded sheet.
use super::{GRID_LIMIT, TEXT_LIMIT, Viewer, cell, column, escape, invalid_book, too_big};
use crate::files::FileBytes;
use calamine::{DataType, Reader, SheetType, SheetVisible, Xls, Xlsx};
use std::{
    fmt::Write,
    io::{self, Cursor, Error, Read},
    ops::Range,
    sync::{Arc, Mutex, OnceLock},
};

const PAGE_BYTES: usize = 256 * 1024;
const INDEX_STRIDE: usize = 32;
const RETAIN_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone)]
struct Page {
    rows: Range<usize>,
    part: usize,
}
#[derive(Debug)]
struct Layout {
    rows: usize,
    columns: usize,
    pages: Vec<Page>,
}
impl Layout {
    fn new(columns: usize, sizes: &[u32], csv: bool) -> Self {
        // Count raw text before escaping. Even "&" expands at most fivefold.
        // Split exceptional rows on UTF-8 boundaries instead of losing values.
        let limit = (24_000 / columns.max(1)).clamp(1, 2000);
        let mut pages = Vec::new();
        let (mut start, mut total) = (0, 0);
        for (i, &size) in sizes.iter().enumerate() {
            let size = size as usize;
            if i > start && (i - start >= limit || total + size > PAGE_BYTES) {
                // CSV headers are already repeated by draw(). Don't emit a
                // blank body before a large first record.
                if !csv || start != 0 || i != 1 {
                    pages.push(Page {
                        rows: start..i,
                        part: 0,
                    });
                }
                start = i;
                total = 0;
            }
            if size > PAGE_BYTES {
                for part in 0..size.div_ceil(PAGE_BYTES) {
                    pages.push(Page {
                        rows: i..i + 1,
                        part,
                    });
                }
                start = i + 1;
                total = 0;
            } else {
                total += size;
            }
        }
        if start < sizes.len() {
            pages.push(Page {
                rows: start..sizes.len(),
                part: 0,
            });
        }
        Self {
            rows: sizes.len(),
            columns,
            pages,
        }
    }

    fn row<'a>(
        &self,
        out: &mut String,
        index: usize,
        part: usize,
        mut values: impl Iterator<Item = &'a str>,
    ) {
        write!(out, "<tr><th>{}</th>", index + 1).unwrap();
        let start = part * PAGE_BYTES;
        let mut offset = 0;
        for _ in 0..self.columns {
            let value = values.next().unwrap_or_default();
            let boundary = |byte: usize| {
                let mut i = byte.saturating_sub(offset).min(value.len());
                while !value.is_char_boundary(i) {
                    i -= 1;
                }
                i
            };
            let text = &value[boundary(start)..boundary(start + PAGE_BYTES)];
            offset += value.len();
            out.push_str(
                if !text.is_empty() && text.len() == value.len() && text.parse::<f64>().is_ok() {
                    "<td class=num>"
                } else {
                    "<td>"
                },
            );
            escape(out, text);
            out.push_str("</td>");
        }
        out.push_str("</tr>");
    }

    fn draw(
        &self,
        out: &mut String,
        index: usize,
        english: bool,
        csv: Option<&Delimited>,
        cells: Option<&Cells>,
    ) -> io::Result<()> {
        let Some(page) = self
            .pages
            .get(index.min(self.pages.len().saturating_sub(1)))
        else {
            out.push_str(if english {
                "<p>Empty table</p>"
            } else {
                "<p>表格为空</p>"
            });
            return Ok(());
        };
        out.push_str("<table><thead><tr><th></th>");
        for col in 0..self.columns {
            write!(out, "<th>{}</th>", column(col)).unwrap();
        }
        out.push_str("</tr>");
        if let Some(data) = csv {
            let mut record = csv::StringRecord::new();
            let mut header = data.reader(0);
            header.read_record(&mut record).map_err(|_| invalid_csv())?;
            self.row(
                out,
                0,
                if page.rows.start == 0 { page.part } else { 0 },
                record.iter(),
            );
            out.push_str("</thead><tbody>");
            let start = page.rows.start.max(1);
            if start < page.rows.end {
                let block = start / INDEX_STRIDE;
                let mut reader = data.reader(data.offsets[block] as usize);
                for i in block * INDEX_STRIDE..page.rows.end {
                    if !reader.read_record(&mut record).map_err(|_| invalid_csv())? {
                        return Err(invalid_csv());
                    }
                    if i >= start {
                        self.row(out, i, page.part, record.iter());
                    }
                }
            }
        } else if let Some(cells) = cells {
            out.push_str("</thead><tbody>");
            for i in page.rows.clone() {
                self.row(out, i, page.part, cells.row(i));
            }
        }
        out.push_str("</tbody></table>");
        Ok(())
    }
}

#[derive(Debug)]
pub struct Sheet {
    pub name: String,
    layout: OnceLock<Layout>,
    source: Source,
}
#[derive(Debug)]
enum Source {
    Csv(Delimited),
    Excel(Arc<Book>, usize),
}
impl Sheet {
    pub fn row_count(&self) -> usize {
        self.layout.get().map_or(0, |v| v.rows)
    }
    pub fn columns(&self) -> usize {
        self.layout.get().map_or(0, |v| v.columns)
    }
    pub fn pages(&self) -> usize {
        self.layout.get().map_or(1, |v| v.pages.len().max(1))
    }
    pub(super) fn render(&self, out: &mut String, page: usize, english: bool) -> io::Result<()> {
        match &self.source {
            Source::Csv(csv) => {
                self.layout
                    .get()
                    .unwrap()
                    .draw(out, page, english, Some(csv), None)
            }
            Source::Excel(book, index) => book.render(self, *index, out, page, english),
        }
    }
}

#[derive(Debug)]
struct Delimited {
    bytes: Arc<FileBytes>,
    first: usize,
    delimiter: u8,
    offsets: Vec<u32>,
}
fn invalid_csv() -> Error {
    Error::other("无法解析 CSV 文件")
}
impl Delimited {
    fn reader(&self, start: usize) -> csv::Reader<impl Read + '_> {
        // Lead with an ignored blank record so a BOM *inside* the file,
        // at the start of a later block, stays part of the user's field.
        csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .delimiter(self.delimiter)
            .from_reader((&b"\n"[..]).chain(&self.bytes[self.first + start..]))
    }
}

pub(super) fn csv(bytes: Arc<FileBytes>) -> io::Result<Viewer> {
    let bytes = if std::str::from_utf8(&bytes).is_ok() {
        bytes
    } else {
        let (text, _, error) = encoding_rs::GB18030.decode(&bytes);
        if error {
            return Err(Error::other("无法识别 CSV 编码"));
        }
        Arc::new(text.into_owned().into_bytes().into())
    };
    if bytes.contains(&0) {
        return Err(Error::other("无法识别 CSV 编码"));
    }
    let mut first = if bytes.starts_with(b"\xef\xbb\xbf") {
        3
    } else {
        0
    };
    let mut delimiter = b',';
    let prefix = &bytes[first..];
    if prefix.len() >= 6
        && prefix[..4].eq_ignore_ascii_case(b"sep=")
        && (prefix[5] == b'\n' || prefix[5..].starts_with(b"\r\n"))
    {
        delimiter = prefix[4];
        first += if prefix[5] == b'\n' { 6 } else { 7 };
    }
    let mut data = Delimited {
        bytes,
        first,
        delimiter,
        offsets: vec![],
    };
    let mut sizes = Vec::new();
    let mut columns = 0;
    let mut offsets = Vec::new();
    {
        let mut reader = data.reader(0);
        let mut record = csv::ByteRecord::new();
        while reader
            .read_byte_record(&mut record)
            .map_err(|_| invalid_csv())?
        {
            columns = columns.max(record.len());
            if columns > 16384 || columns * (sizes.len() + 1) > GRID_LIMIT {
                return Err(too_big());
            }
            if sizes.len() % INDEX_STRIDE == 0 {
                let pos = record.position().ok_or_else(invalid_csv)?.byte();
                offsets.push(u32::try_from(pos.saturating_sub(1)).map_err(|_| too_big())?);
            }
            sizes.push(record.as_slice().len() as u32);
        }
    }
    data.offsets = offsets;
    let layout = Layout::new(columns, &sizes, true).into();
    Ok(Viewer::Table {
        sheets: vec![Sheet {
            name: String::new(),
            layout,
            source: Source::Csv(data),
        }],
        csv: true,
    })
}

#[derive(Default, Debug, Clone, Copy)]
struct Budget {
    cells: usize,
    bytes: usize,
    // The validated sheet is too large for the compact values cache.
    paged: bool,
}

#[derive(Debug)]
struct Book {
    bytes: Arc<FileBytes>,
    cache: Mutex<Cache>,
}
#[derive(Debug)]
struct Cache {
    // Count each visited sheet once, including after its contents were evicted.
    usage: Vec<Budget>,
    current: Option<(usize, Cells)>,
}

#[derive(Debug)]
struct Location {
    row: u32,
    column: u32,
    start: u32,
    end: u32,
}
#[derive(Debug, Default)]
struct Cells {
    text: String,
    locations: Vec<Location>,
}
impl Cells {
    fn row(&self, row: usize) -> impl Iterator<Item = &str> {
        let mut at = self.locations.partition_point(|p| (p.row as usize) < row);
        (0..).map(move |col| {
            let mut text = "";
            while let Some(pos) = self.locations.get(at)
                && pos.row as usize == row
                && pos.column == col
            {
                text = &self.text[pos.start as usize..pos.end as usize];
                at += 1;
            }
            text
        })
    }
    fn fits(&self, len: usize) -> bool {
        // Test both growing allocations *before* inserting a large cell.
        let growing = |required: usize, cap: usize| {
            if required > cap {
                required.max(2 * cap).max(8)
            } else {
                cap
            }
        };
        let bytes = growing(self.text.len() + len, self.text.capacity());
        let entries = growing(self.locations.len() + 1, self.locations.capacity());
        bytes + entries * std::mem::size_of::<Location>() <= RETAIN_BYTES
    }

    fn push(&mut self, r: usize, c: usize, text: &str) {
        let start = self.text.len();
        self.text.push_str(text);
        self.locations.push(Location {
            row: r as u32,
            column: c as u32,
            start: start as u32,
            end: self.text.len() as u32,
        });
    }

    fn sorted(mut self) -> Self {
        if !self.locations.is_sorted_by_key(|p| (p.row, p.column)) {
            self.locations.sort_by_key(|p| (p.row, p.column));
        }
        self
    }
}

#[derive(Default)]
struct Collect {
    other: Budget,
    usage: Budget,
    columns: usize,
    sizes: Vec<u32>,
    values: Cells,
    scratch: String,
    entries: usize,
    // Present only on a second pass over immutable, validated bytes.
    target: Option<Range<usize>>,
}
impl Collect {
    fn wants(&self, row: usize) -> bool {
        self.target.as_ref().is_none_or(|rows| rows.contains(&row))
    }

    fn put(&mut self, r: usize, c: usize, value: &impl DataType) -> io::Result<()> {
        if value.is_empty() || !self.wants(r) {
            return Ok(());
        }
        if c >= 16384 || r >= GRID_LIMIT {
            return Err(too_big());
        }
        let text = cell(value, &mut self.scratch);
        if self.target.is_some() {
            self.values.push(r, c, text);
            return Ok(());
        }
        self.columns = self.columns.max(c + 1);
        let rows = self.sizes.len().max(r + 1);
        self.usage.cells = self.columns * rows;
        self.usage.bytes += text.len();
        self.entries += 1;
        if self.other.cells + self.usage.cells > GRID_LIMIT
            || self.other.bytes + self.usage.bytes > TEXT_LIMIT
            || self.entries > GRID_LIMIT
        {
            return Err(too_big());
        }
        if self.sizes.len() < rows {
            self.sizes.resize(rows, 0);
        }
        self.sizes[r] += text.len() as u32;
        if !self.usage.paged {
            if self.values.fits(text.len()) {
                self.values.push(r, c, text);
            } else {
                self.usage.paged = true;
                self.values = Cells::default();
            }
        }
        Ok(())
    }
}

fn collect_sheet(
    mut read: impl FnMut(&mut Collect) -> io::Result<()>,
    sheet: &Sheet,
    cache: &mut Cache,
    index: usize,
    page: usize,
) -> io::Result<Cells> {
    if !cache.usage[index].paged {
        let mut data = Collect::default();
        for (i, usage) in cache.usage.iter().enumerate() {
            if i != index {
                data.other.bytes += usage.bytes;
                data.other.cells += usage.cells;
            }
        }
        read(&mut data)?;
        sheet
            .layout
            .get_or_init(|| Layout::new(data.columns, &data.sizes, false));
        cache.usage[index] = data.usage;
        if !data.usage.paged {
            return Ok(data.values.sorted());
        }
    }
    // A byte-limited first page can end well before the row limit. Wait
    // for the actual page boundaries, including on a first jump to page N.
    let layout = sheet.layout.get().ok_or_else(invalid_book)?;
    let requested = layout
        .pages
        .get(page.min(layout.pages.len().saturating_sub(1)))
        .ok_or_else(invalid_book)?;
    let mut data = Collect {
        target: Some(requested.rows.clone()),
        ..Default::default()
    };
    read(&mut data)?;
    Ok(data.values.sorted())
}
fn read_xlsx(book: &mut Xlsx<Cursor<&[u8]>>, name: &str, dst: &mut Collect) -> io::Result<()> {
    // Do not allocate from untrusted worksheet dimensions.
    let mut reader = book
        .worksheet_cells_reader(name)
        .map_err(|_| invalid_book())?;
    while let Some(item) = reader.next_cell().map_err(|_| invalid_book())? {
        let (r, c) = item.get_position();
        dst.put(r as usize, c as usize, item.get_value())?;
    }
    Ok(())
}

fn read_xls(book: &mut Xls<Cursor<&[u8]>>, name: &str, dst: &mut Collect) -> io::Result<()> {
    let range = book.worksheet_range(name).map_err(|_| invalid_book())?;
    let (top, left) = range.start().unwrap_or_default();
    for (r, c, value) in range.used_cells() {
        dst.put(top as usize + r, left as usize + c, value)?;
    }
    Ok(())
}

impl Book {
    fn render(
        &self,
        sheet: &Sheet,
        index: usize,
        out: &mut String,
        page: usize,
        english: bool,
    ) -> io::Result<()> {
        let mut cache = self.cache.lock().map_err(|_| invalid_book())?;
        if cache.current.as_ref().is_none_or(|(i, _)| *i != index) {
            cache.current = None;
            let file = Cursor::new(self.bytes.as_slice());
            let cells = if self.bytes.starts_with(b"PK") {
                let mut book = Xlsx::new(file).map_err(|_| invalid_book())?;
                collect_sheet(
                    |dst| read_xlsx(&mut book, &sheet.name, dst),
                    sheet,
                    &mut cache,
                    index,
                    page,
                )?
            } else {
                let mut book = Xls::new(file).map_err(|_| invalid_book())?;
                collect_sheet(
                    |dst| read_xls(&mut book, &sheet.name, dst),
                    sheet,
                    &mut cache,
                    index,
                    page,
                )?
            };
            if cache.usage[index].paged {
                return sheet
                    .layout
                    .get()
                    .unwrap()
                    .draw(out, page, english, None, Some(&cells));
            }
            cache.current = Some((index, cells));
        }
        let (_, cells) = cache.current.as_ref().unwrap();
        sheet
            .layout
            .get()
            .unwrap()
            .draw(out, page, english, None, Some(cells))
    }
}

pub(super) fn excel(bytes: Arc<FileBytes>) -> io::Result<Viewer> {
    let file = Cursor::new(bytes.as_slice());
    let names = if bytes.starts_with(b"PK") {
        let mut zip = zip::ZipArchive::new(file.clone()).map_err(|_| invalid_book())?;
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
        visible(
            Xlsx::new(file)
                .map_err(|_| invalid_book())?
                .sheets_metadata(),
        )?
    } else if bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]) {
        visible(
            Xls::new(file)
                .map_err(|_| invalid_book())?
                .sheets_metadata(),
        )?
    } else {
        return Err(invalid_book());
    };
    let book = Arc::new(Book {
        bytes,
        cache: Mutex::new(Cache {
            usage: vec![Budget::default(); names.len()],
            current: None,
        }),
    });
    let sheets = names
        .into_iter()
        .enumerate()
        .map(|(i, name)| Sheet {
            name,
            layout: OnceLock::new(),
            source: Source::Excel(book.clone(), i),
        })
        .collect();
    Ok(Viewer::Table { sheets, csv: false })
}
fn visible(meta: &[calamine::Sheet]) -> io::Result<Vec<String>> {
    let names = meta
        .iter()
        .filter(|s| s.typ == SheetType::WorkSheet && s.visible == SheetVisible::Visible)
        .map(|s| s.name.clone())
        .collect::<Vec<_>>();
    if names.is_empty() {
        return Err(Error::other("没有可见的工作表"));
    }
    if names.len() > 256 {
        return Err(Error::other("工作表过多，最多支持 256 张"));
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use calamine::{CellErrorType, Data, DataRef};

    #[test]
    fn workbook_strings_are_borrowed_and_formatted_values_match_excel() {
        let mut scratch = String::new();
        let shared = String::from("原值😀");
        let value = DataRef::SharedString(&shared);
        assert!(std::ptr::eq(cell(&value, &mut scratch), shared.as_str()));
        for (value, expected) in [
            (DataRef::DateTimeIso("2026-12-29".into()), "2026-12-29"),
            (DataRef::DurationIso("PT2H".into()), "PT2H"),
            (DataRef::Float(-12.25), "-12.25"),
            (DataRef::Int(0), "0"),
            (DataRef::Error(CellErrorType::Div0), "#DIV/0!"),
            (DataRef::Bool(false), "FALSE"),
            (DataRef::Empty, ""),
        ] {
            assert_eq!(cell(&value, &mut scratch), expected);
            assert_eq!(cell(&Data::from(value), &mut scratch), expected);
        }
    }

    #[test]
    fn csv_reuses_snapshot_and_seeks_by_records_not_newlines() -> io::Result<()> {
        let mut text = String::from("\u{feff}sep=;\r\n号;列\r\n");
        for i in 1..4110 {
            writeln!(text, "{i};\"中文\r\n第{i}行\"\r").unwrap();
        }
        let bytes = Arc::new(FileBytes::from(text.into_bytes()));
        let Viewer::Table { sheets, .. } = csv(bytes.clone())? else {
            panic!()
        };
        let sheet = &sheets[0];
        let Source::Csv(data) = &sheet.source else {
            panic!()
        };
        assert!(Arc::ptr_eq(&data.bytes, &bytes));
        assert_eq!(data.offsets.len(), 4110usize.div_ceil(INDEX_STRIDE));
        assert_eq!(sheet.pages(), 3);
        for page in [2, 0, 1] {
            let mut html = String::new();
            sheet.render(&mut html, page, false)?;
            let start = (page * 2000).max(1);
            assert!(html.contains("<td>号</td><td>列</td>"));
            assert!(html.contains(&format!("第{start}行")));
            assert!(!html.contains(&format!("第{}行", start - 1)));
        }
        Ok(())
    }

    #[test]
    fn split_html_preserves_every_byte_at_utf8_boundary() -> io::Result<()> {
        let text = format!(
            "header\n{}😀{}中文",
            "&".repeat(PAGE_BYTES - 1),
            "<".repeat(PAGE_BYTES)
        );
        let Viewer::Table { sheets, .. } = csv(Arc::new(text.into_bytes().into()))? else {
            panic!()
        };
        let sheet = &sheets[0];
        assert_eq!(sheet.pages(), 3);
        let mut pages = String::new();
        for part in 0..sheet.pages() {
            let mut html = String::new();
            sheet.render(&mut html, part, false)?;
            assert!(html.len() < PAGE_BYTES * 6);
            pages.push_str(&html);
        }
        assert_eq!(pages.matches("&amp;").count(), PAGE_BYTES - 1);
        assert_eq!(pages.matches("&lt;").count(), PAGE_BYTES);
        assert_eq!(pages.matches("😀").count(), 1);
        assert_eq!(pages.matches("中文").count(), 1);
        Ok(())
    }

    #[test]
    fn large_sheet_keeps_only_the_requested_rows_even_for_a_first_jump() -> io::Result<()> {
        let Viewer::Table { sheets, .. } = excel(Arc::new(
            include_bytes!("../../../tests/viewer/sales.xlsx")
                .to_vec()
                .into(),
        ))?
        else {
            panic!()
        };
        let sheet = &sheets[0];
        let Source::Excel(book, _) = &sheet.source else {
            panic!()
        };
        let mut cache = book.cache.lock().unwrap();
        let mut scans = 0;
        let value = Data::String("中".repeat(10_000));
        for (page, start, end) in [(12, 96, 104), (0, 0, 8), (99, 280, 281)] {
            let cells = collect_sheet(
                |data| {
                    scans += 1;
                    for i in 0..281 {
                        data.put(i, 0, &Data::Int(i as i64))?;
                        data.put(i, 1, &value)?;
                    }
                    Ok(())
                },
                sheet,
                &mut cache,
                0,
                page,
            )?;
            assert!(cache.usage[0].paged);
            assert_eq!(cache.usage[0].cells, 562);
            assert_eq!(cells.locations.len(), (end - start) * 2);
            assert!(cells.text.len() <= PAGE_BYTES);
            assert_eq!(cells.row(start).next().unwrap(), start.to_string());
            assert_eq!(cells.row(end - 1).next().unwrap(), (end - 1).to_string());
        }
        assert_eq!(scans, 4);
        assert_eq!(sheet.pages(), 36);
        Ok(())
    }

    #[test]
    fn excel_keeps_only_the_current_sheet_and_counts_visited_sheets_once() -> io::Result<()> {
        let Viewer::Table { sheets, .. } = excel(Arc::new(
            include_bytes!("../../../tests/viewer/sales.xlsx")
                .to_vec()
                .into(),
        ))?
        else {
            panic!()
        };
        let Source::Excel(book, _) = &sheets[0].source else {
            panic!()
        };
        assert!(sheets.iter().all(|s| s.layout.get().is_none()));
        let mut first = 0;
        for index in [0, 1, 0] {
            let mut out = String::new();
            sheets[index].render(&mut out, 0, false)?;
            let cache = book.cache.lock().unwrap();
            assert_eq!(cache.current.as_ref().unwrap().0, index);
            if first == 0 {
                assert_eq!(cache.usage[1].cells, 0);
                first = cache.usage[0].cells;
            }
            assert_eq!(cache.usage[0].cells, first);
        }
        let mut dst = Collect::default();
        assert!(dst.put(1_000_000, 3, &Data::Int(1)).is_err());
        assert!(dst.put(99, 16383, &Data::Int(1)).is_err());
        Ok(())
    }
}
