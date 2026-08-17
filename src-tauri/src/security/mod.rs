use std::sync::OnceLock;

use regex::Regex;

const RETAINED_BYTES: usize = 512;

fn secret_patterns() -> &'static [Regex] {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        vec![
            Regex::new(
                r"(?i)(api[_-]?key|access[_-]?token|authorization)(\s*[:=]\s*)([^\s\x1b]{8,})",
            )
            .unwrap(),
            Regex::new(r"(?i)bearer\s+[A-Za-z0-9._~+/=-]{12,}").unwrap(),
            Regex::new(r"(?:sk-ant-|sk-|AIza)[A-Za-z0-9_-]{12,}").unwrap(),
        ]
    })
}

pub fn redact(input: &str) -> String {
    secret_patterns()
        .iter()
        .fold(input.to_owned(), |text, pattern| {
            pattern
                .replace_all(&text, |captures: &regex::Captures<'_>| {
                    if captures.len() >= 4 {
                        format!("{}{}[REDACTED]", &captures[1], &captures[2])
                    } else {
                        "[REDACTED]".to_owned()
                    }
                })
                .into_owned()
        })
}

#[derive(Debug, Default)]
pub struct StreamingRedactor {
    pending: Vec<u8>,
}

impl StreamingRedactor {
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        if self.pending.len() <= RETAINED_BYTES {
            return String::new();
        }
        let mut split = self.pending.len() - RETAINED_BYTES;
        while split > 0 && self.pending[split] & 0b1100_0000 == 0b1000_0000 {
            split -= 1;
        }
        let ready = self.pending.drain(..split).collect::<Vec<_>>();
        redact(&String::from_utf8_lossy(&ready))
    }

    pub fn finish(mut self) -> String {
        redact(&String::from_utf8_lossy(&std::mem::take(&mut self.pending)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_common_secret_shapes() {
        let text = "API_KEY=super-secret-value\nAuthorization: Bearer abcdefghijklmnopqrstuvwxyz\nsk-ant-abcdefghijklmnop";
        let redacted = redact(text);
        assert!(!redacted.contains("super-secret-value"));
        assert!(!redacted.contains("abcdefghijklmnopqrstuvwxyz"));
        assert!(!redacted.contains("sk-ant-abcdefghijklmnop"));
        assert_eq!(redacted.matches("[REDACTED]").count(), 3);
    }

    #[test]
    fn redacts_a_secret_split_across_pty_chunks() {
        let mut redactor = StreamingRedactor::default();
        let mut output = redactor.push(&vec![b'x'; RETAINED_BYTES]);
        output.push_str(&redactor.push(b"\nAPI_KEY=super-"));
        output.push_str(&redactor.push(b"secret-value\n"));
        output.push_str(&redactor.finish());
        assert!(!output.contains("super-secret-value"));
        assert!(output.contains("API_KEY=[REDACTED]"));
    }
}
