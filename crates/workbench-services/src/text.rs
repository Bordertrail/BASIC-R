// Match NSString's line boundaries. Keep terminators so consumers can
// derive source byte and UTF-16 offsets without normalizing the input.
pub(crate) const LINE_END: [char; 5] = ['\r', '\n', '\u{85}', '\u{2028}', '\u{2029}'];
pub(crate) fn lines(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let len = match text.find(LINE_END) {
            Some(index) => {
                let rest = &text[index..];
                index
                    + if rest.starts_with("\r\n") {
                        2
                    } else {
                        rest.chars().next().unwrap().len_utf8()
                    }
            }
            None => text.len(),
        };
        let (line, tail) = text.split_at(len);
        text = tail;
        Some(line)
    })
}
