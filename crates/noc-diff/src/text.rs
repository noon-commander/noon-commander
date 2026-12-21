//! Byte positions and logical lines in the raw and painted views of a comparison.

use tokio_util::sync::CancellationToken;

const BLOCK: usize = 64 << 10;

/// One count per complete block keeps both directions of lookup within 64 KiB of text.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct IndexedText {
    bytes: Vec<u8>,
    /// The number of line feeds through each block, including one at its last byte.
    through: Vec<usize>,
}

fn feeds(bytes: &[u8]) -> usize {
    bytes.iter().map(|&byte| usize::from(byte == b'\n')).sum()
}

impl IndexedText {
    /// Index a complete comparison on the layout worker.
    pub fn new(bytes: Vec<u8>, cancel: &CancellationToken) -> Option<Self> {
        Self::chunk(bytes, 0, 0, cancel)
    }

    /// The worker knows how many bytes and lines precede this batch. The first block can
    /// start in an earlier batch, so the UI only has to append the finished counts.
    pub(crate) fn chunk(
        bytes: Vec<u8>,
        before: usize,
        mut lines: usize,
        cancel: &CancellationToken,
    ) -> Option<Self> {
        let used = before % BLOCK;
        let mut through = Vec::with_capacity((used + bytes.len()) / BLOCK);
        let mut start = 0;
        for end in (BLOCK - used..=bytes.len()).step_by(BLOCK) {
            if cancel.is_cancelled() {
                return None;
            }
            lines += feeds(&bytes[start..end]);
            through.push(lines);
            start = end;
        }
        Some(Self { bytes, through })
    }

    pub(crate) fn append(&mut self, tail: &mut Self) {
        self.bytes.append(&mut tail.bytes);
        self.through.append(&mut tail.through);
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    fn before(&self, block: usize) -> usize {
        block.checked_sub(1).map_or(0, |i| self.through[i])
    }

    pub(crate) fn line(&self, byte: usize) -> usize {
        let block = byte / BLOCK;
        self.before(block) + feeds(&self.bytes[block * BLOCK..byte])
    }

    pub(crate) fn offset(&self, line: usize) -> usize {
        // A long line can span blocks with identical counts. Find the first block containing
        // the line feed just before the requested line.
        let block = self.through.partition_point(|&count| count < line);
        let start = block * BLOCK;
        let bytes = &self.bytes[start..(start + BLOCK).min(self.bytes.len())];
        start
            + bytes
                .split_inclusive(|&byte| byte == b'\n')
                .take(line - self.before(block))
                .map(<[u8]>::len)
                .sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_starts_survive_repeated_counts_empty_lines_and_a_missing_final_feed() {
        let mut bytes = vec![b'x'; 4 * BLOCK + 3];
        bytes[1] = b'\n';
        bytes[3 * BLOCK..3 * BLOCK + 2].copy_from_slice(b"\n\n");
        bytes[4 * BLOCK - 2..].copy_from_slice(b"\r\n\n\nz");
        let text = IndexedText::new(bytes, &CancellationToken::new()).unwrap();
        assert_eq!(text.through, [1, 1, 1, 4]);
        let starts = [
            0,
            2,
            3 * BLOCK + 1,
            3 * BLOCK + 2,
            4 * BLOCK,
            4 * BLOCK + 1,
            4 * BLOCK + 2,
        ];
        for (line, byte) in starts.into_iter().enumerate() {
            assert_eq!(text.offset(line), byte);
            assert_eq!(text.line(byte), line);
            if byte > 0 {
                assert_eq!(text.line(byte - 1), line - 1);
            }
        }
        assert_eq!(text.offset(starts.len()), text.as_slice().len());
    }

    #[test]
    fn batches_can_end_at_a_boundary_or_span_several_blocks() {
        let cancel = CancellationToken::new();
        let mut text = IndexedText::default();
        for batch in [
            vec![b'\n'; BLOCK - 1],
            vec![b'\n'],
            b"x\n".to_vec(),
            b"y\r\n".repeat(BLOCK),
        ] {
            let before = text.as_slice().len();
            let lines = feeds(text.as_slice());
            let mut chunk = IndexedText::chunk(batch, before, lines, &cancel).unwrap();
            text.append(&mut chunk);
            let whole = IndexedText::new(text.as_slice().to_vec(), &cancel).unwrap();
            assert_eq!(text.through, whole.through);
        }
        assert_eq!(text.line(BLOCK), BLOCK);
        assert_eq!(text.offset(BLOCK), BLOCK);
        assert_eq!(text.offset(2 * BLOCK + 1), text.as_slice().len());
    }
}
