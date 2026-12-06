use std::fs;
use std::path::Path;

/// Metadata read from the last lines of an `.epw` file: `id/part/version/.../contributor/...` and a
/// trailing `Source=...` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpwMeta {
    pub id: u32,
    pub part: String,
    pub version: String,
    pub contributor: u32,
    pub source: String,
}

impl EpwMeta {
    pub fn parse_file(path: &Path, fallback_part: &str) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
        Self::parse(&text, fallback_part)
    }

    pub fn parse(text: &str, fallback_part: &str) -> Result<Self, String> {
        let mut meta = None;
        let mut source = String::new();

        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(rest) = line.strip_prefix("Source=") {
                source = rest.trim().to_string();
                continue;
            }
            if meta.is_some() || !line.contains('/') {
                continue;
            }
            let candidate = line.trim_start_matches('#').trim().trim_start_matches('/');
            let fields: Vec<&str> = candidate.split('/').collect();
            if fields.len() < 3 {
                continue;
            }
            if let Ok(id) = fields[0].trim().parse::<u32>() {
                let field_part = fields[1].trim().trim_matches('"');
                // Current CSE archives put the numeric account ID in field 1;
                // older archives put the part name there. Prefer the EPW
                // filename when the field is numeric.
                let part =
                    if field_part.is_empty() || field_part.chars().all(|c| c.is_ascii_digit()) {
                        fallback_part.trim()
                    } else {
                        field_part
                    };
                if !part.is_empty() {
                    meta = Some(Self {
                        id,
                        part: part.to_string(),
                        version: fields[2].trim().to_string(),
                        contributor: fields
                            .get(4)
                            .and_then(|v| v.trim().parse::<u32>().ok())
                            .unwrap_or(0),
                        source: String::new(),
                    });
                }
            }
        }

        match meta {
            Some(mut value) => {
                value.source = source;
                Ok(value)
            }
            None => {
                let part = fallback_part.trim();
                if part.is_empty() {
                    Err("no EPW metadata line found".to_string())
                } else {
                    Ok(Self {
                        id: 0,
                        part: part.to_string(),
                        version: String::new(),
                        contributor: 0,
                        source,
                    })
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::EpwMeta;

    #[test]
    fn parses_original_layout() {
        let text = "Something\n6648/NE555DR/2/2.37/8/4/Integrated Circuit\nSource=SamacSys\n";
        let meta = EpwMeta::parse(text, "fallback").unwrap();
        assert_eq!(meta.id, 6648);
        assert_eq!(meta.part, "NE555DR");
        assert_eq!(meta.version, "2");
        // Field index 4 is the contributor warning flag read into local 25 by
        // the original IL (the following field is the category count).
        assert_eq!(meta.contributor, 8);
        assert_eq!(meta.source, "SamacSys");
    }

    #[test]
    fn uses_filename_when_epw_has_numeric_part_field() {
        let text = "6648/1796784/2.50/8/4/Integrated Circuit\nSource=SamacSys\n";
        let meta = EpwMeta::parse(text, "LM358DR").unwrap();
        assert_eq!(meta.id, 6648);
        assert_eq!(meta.part, "LM358DR");
        assert_eq!(meta.version, "2.50");
    }

    #[test]
    fn falls_back_to_filename() {
        let meta = EpwMeta::parse("no metadata", "LIB_NE555DR").unwrap();
        assert_eq!(meta.part, "LIB_NE555DR");
    }
}
