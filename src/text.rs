//! Source-position helpers shared by scanning and tests.

/// Splits `src` into (line, UTF-16 column) pairs cheaply: positions asked in
/// increasing byte order cost about one pass over the text in total.
pub struct LineIndex<'a> {
    src: &'a str,
    at: usize,
    line: u32,
    col: u32,
}

impl<'a> LineIndex<'a> {
    pub fn new(src: &'a str) -> Self {
        LineIndex {
            src,
            at: 0,
            line: 0,
            col: 0,
        }
    }

    pub fn of(&mut self, byte: usize) -> (u32, u32) {
        let byte = byte.min(self.src.len());
        if byte < self.at {
            *self = LineIndex::new(self.src);
        }
        for ch in self.src[self.at..byte].chars() {
            if ch == '\n' {
                self.line += 1;
                self.col = 0;
            } else {
                self.col += ch.len_utf16() as u32;
            }
        }
        self.at = byte;
        (self.line, self.col)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_are_zero_based_utf16_columns() {
        let mut ix = LineIndex::new("a\n😀b");
        assert_eq!(ix.of(0), (0, 0));
        assert_eq!(ix.of(2), (1, 0));
        assert_eq!(ix.of(6), (1, 2));
        assert_eq!(ix.of(2), (1, 0));
    }
}
