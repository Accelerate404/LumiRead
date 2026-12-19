//! Free Dictionary API 免费英文词典（`api.dictionaryapi.dev/api/v2/entries/en/{word}`）。
//!
//! 无需 API Key；404 表示查不到该词条，编排层将其视为「无词典数据」而不报错。
//! 解析规则：取数组第一个 entry；`phonetic` 优先顶层字段，缺失则回退 `phonetics[].text`；
//! `audio_url` 只接受可安全播放的 http/https 地址（`//host/path` 补全为 https，同条目
//! 有 https 时优先 https，其它协议与相对路径忽略）；最多 4 个词性、每词性最多 3 条释义、
//! 释义总数 ≤ 8、例句去重后最多 4 条。

use async_trait::async_trait;
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::translator::http;
use crate::translator::{Definition, DictionaryEntry, DictionaryLookup};

/// 词典端点（英文词条）。
const DICTIONARY_ENDPOINT: &str = "https://api.dictionaryapi.dev/api/v2/entries/en";
/// 错误提示里的服务名。
const SERVICE_NAME: &str = "词典";

/// 最多取几个词性。
const MAX_MEANINGS: usize = 4;
/// 每个词性最多取几条释义。
const MAX_DEFINITIONS_PER_MEANING: usize = 3;
/// 释义总数上限。
const MAX_DEFINITIONS: usize = 8;
/// 例句数量上限。
const MAX_EXAMPLES: usize = 4;

/// 免费英文词典客户端。
pub struct DictionaryClient {
    client: reqwest::Client,
}

impl DictionaryClient {
    /// 使用共享 HTTP 客户端构造词典客户端（不发起网络请求）。
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }
}

#[async_trait]
impl DictionaryLookup for DictionaryClient {
    async fn lookup(&self, word: &str) -> AppResult<DictionaryEntry> {
        let trimmed = word.trim();
        if trimmed.is_empty() {
            return Err(AppError::NotFound("空词条".into()));
        }
        let url = format!("{DICTIONARY_ENDPOINT}/{}", urlencoding::encode(trimmed));

        let response = self
            .client
            .get(&url)
            .timeout(http::request_timeout())
            .send()
            .await
            .map_err(|err| http::map_request_error(SERVICE_NAME, err))?;

        let status = response.status().as_u16();
        if status == 404 {
            // 查不到词条：编排层据此跳过词典兜底。
            return Err(AppError::NotFound(trimmed.to_string()));
        }
        let body = response
            .text()
            .await
            .map_err(|err| http::map_request_error(SERVICE_NAME, err))?;
        if !(200..300).contains(&status) {
            return Err(http::map_status_error(SERVICE_NAME, status, &body));
        }
        parse_dictionary_response(&body)
    }
}

/// 解析词典响应（数组，取第一个 entry）。
///
/// - `phonetic`：顶层 `phonetic` 非空优先，否则取第一个非空的 `phonetics[].text`；
/// - `audio_url`：`phonetics[].audio` 中第一个可安全播放的 http/https 地址
///   （`//host/path` 规范为 `https://host/path`；同条目有 https 时优先 https，否则接受 http；
///   `file:`/`data:`/`javascript:`/相对路径等一律忽略）；
/// - `definitions`：最多 4 个词性、每词性最多 3 条、总数 ≤ 8；
/// - `examples`：从取出的 definitions 的 `example` 收集非空值，去重，最多 4 条。
///
/// 空数组 / meanings 为空 / 无有效释义 → `AppError::NotFound`；非 JSON → `AppError::Translate`。
pub fn parse_dictionary_response(body: &str) -> AppResult<DictionaryEntry> {
    let value = http::parse_json_body(SERVICE_NAME, body)?;
    let entries = value
        .as_array()
        .ok_or_else(|| AppError::Translate(format!("{SERVICE_NAME}返回格式异常（应为数组）")))?;
    let entry = entries
        .first()
        .ok_or_else(|| AppError::NotFound("未查到该词条的词典释义".into()))?;

    // 音标：顶层 phonetic 优先，其次 phonetics[].text 中第一个非空项。
    let phonetic = entry
        .get("phonetic")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            entry
                .get("phonetics")
                .and_then(Value::as_array)?
                .iter()
                .filter_map(|item| item.get("text").and_then(Value::as_str))
                .map(str::trim)
                .find(|s| !s.is_empty())
                .map(str::to_string)
        });

    // 发音音频：只接受安全可播放的 http/https；同条目有 https 时优先 https。
    let audio_url = entry
        .get("phonetics")
        .and_then(Value::as_array)
        .and_then(|items| {
            let mut http_fallback: Option<String> = None;
            for item in items {
                let Some(raw) = item.get("audio").and_then(Value::as_str) else {
                    continue;
                };
                let Some(url) = normalize_audio_url(raw) else {
                    continue;
                };
                if url.to_ascii_lowercase().starts_with("https://") {
                    return Some(url);
                }
                if http_fallback.is_none() {
                    http_fallback = Some(url);
                }
            }
            http_fallback
        });

    let meanings = entry
        .get("meanings")
        .and_then(Value::as_array)
        .ok_or_else(|| AppError::NotFound("未查到该词条的词典释义".into()))?;
    if meanings.is_empty() {
        return Err(AppError::NotFound("未查到该词条的词典释义".into()));
    }

    let mut definitions: Vec<Definition> = Vec::new();
    'meanings: for meaning in meanings.iter().take(MAX_MEANINGS) {
        let part_of_speech = meaning
            .get("partOfSpeech")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let Some(items) = meaning.get("definitions").and_then(Value::as_array) else {
            continue;
        };
        for item in items.iter().take(MAX_DEFINITIONS_PER_MEANING) {
            if definitions.len() >= MAX_DEFINITIONS {
                break 'meanings;
            }
            let meaning_text = item
                .get("definition")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if meaning_text.is_empty() {
                continue;
            }
            let example = item
                .get("example")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            definitions.push(Definition {
                part_of_speech: part_of_speech.clone(),
                meaning: meaning_text.to_string(),
                example,
            });
        }
    }

    if definitions.is_empty() {
        return Err(AppError::NotFound("未查到该词条的词典释义".into()));
    }

    // 例句：从取出的释义中收集非空 example，去重（保持首次出现顺序），最多 4 条。
    let mut examples: Vec<String> = Vec::new();
    for definition in &definitions {
        if examples.len() >= MAX_EXAMPLES {
            break;
        }
        if let Some(example) = &definition.example {
            if !examples.iter().any(|existing| existing == example) {
                examples.push(example.clone());
            }
        }
    }

    Ok(DictionaryEntry {
        phonetic,
        audio_url,
        definitions,
        examples,
    })
}

/// 将 `phonetics[].audio` 规范化为可安全播放的 http/https URL；不安全或非法返回 `None`。
///
/// - 协议相对地址 `//host/path` 补全为 `https://host/path`；
/// - 只接受 `http://` / `https://` 且带主机名的合法 URL；
/// - `file:`、`data:`、`javascript:`、相对路径等一律忽略（返回 `None`）。
fn normalize_audio_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = match trimmed.strip_prefix("//") {
        Some(rest) => format!("https://{rest}"),
        None => trimmed.to_string(),
    };
    let lower = candidate.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    let parsed = reqwest::Url::parse(&candidate).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    Some(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_BODY: &str = r#"[
      {
        "word": "hello",
        "phonetic": "/həˈloʊ/",
        "phonetics": [
          {"text": "/həˈloʊ/", "audio": ""},
          {"text": "/hɛˈloʊ/", "audio": "https://api.dictionaryapi.dev/media/pronunciations/en/hello-au.mp3"}
        ],
        "meanings": [
          {
            "partOfSpeech": "noun",
            "definitions": [
              {"definition": "A greeting.", "example": "Hello there!"},
              {"definition": "An utterance of hello."}
            ]
          },
          {
            "partOfSpeech": "verb",
            "definitions": [
              {"definition": "To greet with a hello.", "example": "He helloed me."}
            ]
          }
        ],
        "sourceUrls": ["https://en.wiktionary.org/wiki/hello"]
      }
    ]"#;

    #[test]
    fn parse_full_entry_fields() {
        let entry = parse_dictionary_response(FULL_BODY).expect("完整响应应解析成功");
        assert_eq!(entry.phonetic.as_deref(), Some("/həˈloʊ/"));
        assert_eq!(
            entry.audio_url.as_deref(),
            Some("https://api.dictionaryapi.dev/media/pronunciations/en/hello-au.mp3"),
            "应取第一个非空 audio"
        );
        assert_eq!(entry.definitions.len(), 3);
        assert_eq!(entry.definitions[0].part_of_speech, "noun");
        assert_eq!(entry.definitions[0].meaning, "A greeting.");
        assert_eq!(
            entry.definitions[0].example.as_deref(),
            Some("Hello there!")
        );
        assert_eq!(entry.definitions[1].part_of_speech, "noun");
        assert_eq!(entry.definitions[1].meaning, "An utterance of hello.");
        assert_eq!(entry.definitions[1].example, None);
        assert_eq!(entry.definitions[2].part_of_speech, "verb");
        assert_eq!(
            entry.definitions[2].example.as_deref(),
            Some("He helloed me.")
        );
        assert_eq!(entry.examples, vec!["Hello there!", "He helloed me."]);
    }

    #[test]
    fn parse_falls_back_to_phonetics_text_when_top_level_phonetic_missing() {
        let body = r#"[{"word":"world","phonetics":[{"text":"","audio":""},{"text":"/wɜːrld/","audio":""}],"meanings":[{"partOfSpeech":"noun","definitions":[{"definition":"The Earth."}]}]}]"#;
        let entry = parse_dictionary_response(body).expect("应解析成功");
        assert_eq!(entry.phonetic.as_deref(), Some("/wɜːrld/"));
        assert_eq!(entry.audio_url, None, "没有非空 audio 时应为 None");
    }

    #[test]
    fn parse_audio_normalizes_protocol_relative_url() {
        let body = r#"[{"word":"test","phonetics":[{"text":"/test/","audio":"//ssl.gstatic.com/one.mp3"},{"text":"/test/","audio":"//ssl.gstatic.com/two.mp3"}],"meanings":[{"partOfSpeech":"noun","definitions":[{"definition":"A trial."}]}]}]"#;
        let entry = parse_dictionary_response(body).expect("应解析成功");
        assert_eq!(
            entry.audio_url.as_deref(),
            Some("https://ssl.gstatic.com/one.mp3"),
            "协议相对地址应补全为 https"
        );
        assert_eq!(entry.phonetic.as_deref(), Some("/test/"));
    }

    #[test]
    fn parse_audio_prefers_https_over_http_in_same_entry() {
        let body = r#"[{"word":"test","phonetics":[{"audio":"http://media.example/one.mp3"},{"audio":"https://media.example/two.mp3"}],"meanings":[{"partOfSpeech":"noun","definitions":[{"definition":"A trial."}]}]}]"#;
        let entry = parse_dictionary_response(body).expect("应解析成功");
        assert_eq!(
            entry.audio_url.as_deref(),
            Some("https://media.example/two.mp3")
        );

        // 只有 http 时接受 http（不擅自升级，避免资源不存在）。
        let http_only = r#"[{"word":"test","phonetics":[{"audio":"http://media.example/one.mp3"}],"meanings":[{"partOfSpeech":"noun","definitions":[{"definition":"A trial."}]}]}]"#;
        let entry = parse_dictionary_response(http_only).expect("应解析成功");
        assert_eq!(
            entry.audio_url.as_deref(),
            Some("http://media.example/one.mp3")
        );
    }

    #[test]
    fn parse_audio_ignores_unsafe_schemes_and_relative_paths() {
        // 全部不安全 / 非法：audio_url 为 None。
        let body = r#"[{"word":"test","phonetics":[{"audio":"javascript:alert(1)"},{"audio":"data:audio/mp3;base64,AAAA"},{"audio":"media/hello.mp3"},{"audio":"file:///tmp/hello.mp3"},{"audio":""},{"audio":"https://"}],"meanings":[{"partOfSpeech":"noun","definitions":[{"definition":"A trial."}]}]}]"#;
        let entry = parse_dictionary_response(body).expect("应解析成功");
        assert_eq!(entry.audio_url, None, "不安全/非法音频地址必须被忽略");

        // 前面的不安全地址被跳过，继续找到后面的 https 地址。
        let mixed = r#"[{"word":"test","phonetics":[{"audio":"javascript:alert(1)"},{"audio":"data:audio/mp3;base64,AAAA"},{"audio":"relative/path.mp3"},{"audio":"https://media.example/ok.mp3"}],"meanings":[{"partOfSpeech":"noun","definitions":[{"definition":"A trial."}]}]}]"#;
        let entry = parse_dictionary_response(mixed).expect("应解析成功");
        assert_eq!(
            entry.audio_url.as_deref(),
            Some("https://media.example/ok.mp3")
        );
    }

    #[test]
    fn parse_limits_definitions_and_examples() {
        // 5 个词性，每个 4 条释义（都带 example），其中前 3 条释义的 example 重复。
        let mut meanings = Vec::new();
        for pos_index in 0..5 {
            let mut definitions = Vec::new();
            for def_index in 0..4 {
                let example = if def_index == 0 {
                    "same example".to_string()
                } else {
                    format!("example {pos_index}-{def_index}")
                };
                definitions.push(format!(
                    r#"{{"definition":"meaning {pos_index}-{def_index}","example":"{example}"}}"#
                ));
            }
            meanings.push(format!(
                r#"{{"partOfSpeech":"pos{pos_index}","definitions":[{}]}}"#,
                definitions.join(",")
            ));
        }
        let body = format!(r#"[{{"word":"x","meanings":[{}]}}]"#, meanings.join(","));
        let entry = parse_dictionary_response(&body).expect("应解析成功");

        assert_eq!(
            entry.definitions.len(),
            MAX_DEFINITIONS,
            "释义总数应被限制为 8"
        );
        assert!(entry.definitions.len() <= 8);
        // 最多 4 个词性。
        let positions: std::collections::HashSet<&str> = entry
            .definitions
            .iter()
            .map(|d| d.part_of_speech.as_str())
            .collect();
        assert!(positions.len() <= MAX_MEANINGS, "词性数量应不超过 4");
        assert!(!positions.contains("pos4"), "第 5 个词性不应被取用");
        // 每词性最多 3 条：pos0 只能有 3 条。
        let pos0_count = entry
            .definitions
            .iter()
            .filter(|d| d.part_of_speech == "pos0")
            .count();
        assert_eq!(pos0_count, MAX_DEFINITIONS_PER_MEANING);
        // 例句去重 + 最多 4 条。
        assert!(entry.examples.len() <= MAX_EXAMPLES);
        assert_eq!(
            entry
                .examples
                .iter()
                .filter(|e| e.as_str() == "same example")
                .count(),
            1,
            "重复例句应去重"
        );
        assert_eq!(entry.examples[0], "same example");
    }

    #[test]
    fn parse_takes_first_entry_of_array() {
        let body = r#"[{"word":"one","phonetic":"/wʌn/","meanings":[{"partOfSpeech":"noun","definitions":[{"definition":"First."}]}]},{"word":"two","phonetic":"/tuː/","meanings":[{"partOfSpeech":"noun","definitions":[{"definition":"Second."}]}]}]"#;
        let entry = parse_dictionary_response(body).expect("应解析成功");
        assert_eq!(entry.phonetic.as_deref(), Some("/wʌn/"));
        assert_eq!(entry.definitions[0].meaning, "First.");
    }

    #[test]
    fn parse_empty_array_and_missing_meanings_are_not_found() {
        let empty = parse_dictionary_response("[]").expect_err("空数组应报错");
        assert_eq!(empty.kind(), "not_found");

        let no_meanings =
            parse_dictionary_response(r#"[{"word":"x"}]"#).expect_err("缺少 meanings 应报错");
        assert_eq!(no_meanings.kind(), "not_found");

        let empty_meanings = parse_dictionary_response(r#"[{"word":"x","meanings":[]}]"#)
            .expect_err("空 meanings 应报错");
        assert_eq!(empty_meanings.kind(), "not_found");

        let no_defs = parse_dictionary_response(
            r#"[{"word":"x","meanings":[{"partOfSpeech":"noun","definitions":[]}]}]"#,
        )
        .expect_err("没有有效释义应报错");
        assert_eq!(no_defs.kind(), "not_found");
    }

    #[test]
    fn parse_garbage_json_and_non_array_are_errors() {
        assert!(parse_dictionary_response("not json").is_err());
        assert!(parse_dictionary_response(r#"{"title":"No Definitions Found"}"#).is_err());
        assert!(parse_dictionary_response("<html>error</html>").is_err());
        assert!(parse_dictionary_response("").is_err());
    }

    #[test]
    fn parse_skips_definitions_with_empty_text() {
        let body = r#"[{"word":"x","meanings":[{"partOfSpeech":"noun","definitions":[{"definition":"","example":"ignored"},{"definition":"Real meaning."}]}]}]"#;
        let entry = parse_dictionary_response(body).expect("应解析成功");
        assert_eq!(entry.definitions.len(), 1);
        assert_eq!(entry.definitions[0].meaning, "Real meaning.");
        assert!(
            entry.examples.is_empty(),
            "被跳过的释义的例句不应进入 examples"
        );
    }
}
