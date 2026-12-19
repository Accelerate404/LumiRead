//! 多语言免费划词翻译层。
//!
//! 设计原则：
//! - 只使用免费、无需付费账号/API Key 的翻译与词典接口（Bing 中国网页端点、Google 免费端点、
//!   Bing/Edge、MyMemory、可选的 LibreTranslate 自建实例、Free Dictionary API），**不接入任何 LLM**。
//! - 网络调用与响应解析分离：各 provider 的 `parse_xxx_response` 为纯函数，单测全部离线。
//! - 翻译链路按请求桶排序，失败自动降级到下一个源；某源失败后冷却 45 秒再重试。
//! - 英文单词/短语额外并行查询免费词典，翻译源全部不可用时仍返回词典释义。
//! - 结果写入 SQLite `translation_cache` 表，重复划词零网络请求。

pub mod bing;
pub mod bingcn;
pub mod dictionary;
pub mod google;
pub mod http;
pub mod lang;
pub mod libre;
pub mod mymemory;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::db::{Db, TranslationCacheEntry};
use crate::error::{AppError, AppResult};

pub use lang::{
    cache_key, dictionary_query, guess_source_lang, guess_source_lang_with_confidence,
    normalize_lang_code, normalize_text, supported_languages, LanguageOption, DEFAULT_TARGET_LANG,
};

/// 单段待翻译文本的最大字符数；超过后提示用户分段。
pub const MAX_TRANSLATE_CHARS: usize = 4000;

/// 某翻译源失败后的冷却时长（期间自动降级到其它源，除非用户显式指定该源）。
const FAIL_COOLDOWN: Duration = Duration::from_secs(45);

/// 统一翻译结果（serde camelCase，与前端契约一致）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TranslateResult {
    /// 原文（trim 后，保留内部空白）。
    pub original: String,
    /// 检测到的源语言，如 `en`/`ja`/`zh-CN`；无法判断时为 `auto`/`und`。
    pub detected_lang: String,
    /// 目标语言（原样返回请求值）。
    pub target_lang: String,
    /// 译文；仅词典兜底模式下为 `""`。
    pub translated: String,
    /// 实际使用的翻译源：`bingcn` | `google` | `bing` | `mymemory` | `libre` | `dictionary`。
    pub provider: String,
    /// 是否命中本地缓存。
    pub cached: bool,
    /// 是否处于单词/短语查词模式（`dictionary_query` 命中时为 `true`，前端据此切换单词卡片布局）。
    ///
    /// 始终序列化为 `wordMode`；旧缓存 JSON 缺少该字段时按 `false` 回退。
    #[serde(default)]
    pub word_mode: bool,
    /// 音标（查词成功时返回）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phonetic: Option<String>,
    /// 发音音频 URL（查词成功且有音频时返回）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_url: Option<String>,
    /// 词典释义列表（查词成功且非空时返回）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub definitions: Option<Vec<Definition>>,
    /// 词典例句列表（查词成功且非空时返回）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub examples: Option<Vec<String>>,
    /// 友好的降级/状态提示（如「Google 暂不可用，已切换至 Bing」）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

/// 单条词典释义。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Definition {
    /// 词性，如 `noun`、`verb`。
    pub part_of_speech: String,
    /// 释义文本。
    pub meaning: String,
    /// 例句（可选）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<String>,
}

/// 单个翻译源返回的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderTranslation {
    /// 译文。
    pub translated: String,
    /// 检测到的源语言（未提供时为 `auto`）。
    pub detected_lang: String,
}

/// 词典查询结果（不含译文）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DictionaryEntry {
    /// 音标。
    pub phonetic: Option<String>,
    /// 发音音频 URL。
    pub audio_url: Option<String>,
    /// 释义列表。
    pub definitions: Vec<Definition>,
    /// 例句列表（去重）。
    pub examples: Vec<String>,
}

/// 翻译源统一接口：`id` 为 `bingcn` | `google` | `bing` | `mymemory` | `libre`。
#[async_trait]
pub trait TranslateProvider: Send + Sync {
    /// 翻译源标识（固定为静态字符串，用于冷却表与展示名映射）。
    fn id(&self) -> &'static str;

    /// 将 `text` 翻译为 `target_lang`（LumiRead 语言代码，如 `zh-CN`）。
    async fn translate(&self, text: &str, target_lang: &str) -> AppResult<ProviderTranslation>;
}

/// 词典查询接口（目前实现为 Free Dictionary API）。
#[async_trait]
pub trait DictionaryLookup: Send + Sync {
    /// 查询英文单词/短语的词典信息；查不到返回 `AppError::NotFound`。
    async fn lookup(&self, word: &str) -> AppResult<DictionaryEntry>;
}

/// 一次翻译请求的输入（由缓存感知入口构造，或单测直接构造）。
#[derive(Debug, Clone)]
pub struct TranslateInput {
    /// 原文（trim 后）。
    pub original: String,
    /// 归一化文本（折叠空白），用于词典查询分流与缓存键。
    pub normalized: String,
    /// 目标语言代码（原样回填到结果）。
    pub target_lang: String,
    /// 用户偏好的翻译源（`bingcn`/`google`/`bing`/`mymemory`/`libre`/`fallback`，其余视为 `auto`）。
    pub preferred: Option<String>,
    /// 用户配置的 LibreTranslate 实例地址（非空时才加入链路）。
    pub libre_url: Option<String>,
}

/// 请求桶：把用户偏好映射为固定的缓存键/链路排序标签。
///
/// `bingcn`/`google`/`bing`/`mymemory`/`libre`/`fallback` 各自保留；其余（含 `None`、空串、`auto`）
/// 一律归为 `auto`。缓存键使用这个桶字符串而不是实际命中的 provider，降级后的结果也能复用。
pub fn provider_bucket(preferred: Option<&str>) -> &'static str {
    match preferred
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("bingcn") => "bingcn",
        Some("google") => "google",
        Some("bing") => "bing",
        Some("mymemory") => "mymemory",
        Some("libre") => "libre",
        Some("fallback") => "fallback",
        _ => "auto",
    }
}

/// provider id → 面向用户的展示名。
pub fn provider_display_name(id: &str) -> String {
    match id {
        "bingcn" => "Bing 中国".to_string(),
        "google" => "Google".to_string(),
        "bing" => "Bing".to_string(),
        "mymemory" => "MyMemory".to_string(),
        "libre" => "LibreTranslate".to_string(),
        "dictionary" => "词典".to_string(),
        other => other.to_string(),
    }
}

/// 按请求桶生成翻译源的优先级顺序。
fn chain_order(bucket: &str) -> &'static [&'static str] {
    match bucket {
        // 显式国内源：Bing 中国第一，其后 MyMemory（国内可达）→ Google → Bing → Libre。
        "bingcn" => &["bingcn", "mymemory", "google", "bing", "libre"],
        "google" => &["google", "bingcn", "bing", "mymemory", "libre"],
        "bing" => &["bing", "bingcn", "google", "mymemory", "libre"],
        "mymemory" => &["mymemory", "bingcn", "google", "bing", "libre"],
        "libre" => &["libre", "bingcn", "google", "bing", "mymemory"],
        // UI 的「备用」：国内优先 Bing 中国，再 MyMemory、LibreTranslate、Google、Bing；
        // 当链路中存在 LibreTranslate provider 时，`build_chain` 会把 libre 提到最前。
        "fallback" => &["bingcn", "mymemory", "libre", "google", "bing"],
        // auto / 未知：国内开箱即用，Bing 中国排最前，其后保持 Google → Bing → MyMemory → Libre。
        _ => &["bingcn", "google", "bing", "mymemory", "libre"],
    }
}

/// 翻译链路单次成功调用的结果（内部使用）。
struct ChainOutcome {
    translation: ProviderTranslation,
    provider: &'static str,
    notice: Option<String>,
}

/// 多语言翻译编排器：缓存感知入口的底层执行者。
///
/// - `providers`：生产环境为 Google、Bing、MyMemory（按此顺序）；单测可注入 mock。
/// - `dictionary`：免费英文词典（单测注入 mock）。
/// - `failed_until`：失败冷却表（provider id → 冷却截止时刻），用 std Mutex 保护，
///   只在同步的读写中短暂持锁，绝不跨 await 持有。
pub struct Translator {
    client: reqwest::Client,
    providers: Vec<Arc<dyn TranslateProvider>>,
    dictionary: Arc<dyn DictionaryLookup>,
    failed_until: Mutex<HashMap<&'static str, Instant>>,
}

impl Translator {
    /// 构造生产用编排器：共享 HTTP 客户端 + Bing 中国/Google/Bing/MyMemory + 免费词典（不联网）。
    pub fn production() -> AppResult<Self> {
        let client = http::build_client()?;
        let providers: Vec<Arc<dyn TranslateProvider>> = vec![
            Arc::new(bingcn::BingCnProvider::new(client.clone())),
            Arc::new(google::GoogleProvider::new(client.clone())),
            Arc::new(bing::BingProvider::new(client.clone())),
            Arc::new(mymemory::MyMemoryProvider::new(client.clone())),
        ];
        let dictionary: Arc<dyn DictionaryLookup> =
            Arc::new(dictionary::DictionaryClient::new(client.clone()));
        Ok(Self {
            client,
            providers,
            dictionary,
            failed_until: Mutex::new(HashMap::new()),
        })
    }

    /// 测试专用构造：注入 mock 的翻译源与词典。
    pub fn new_for_test(
        client: reqwest::Client,
        providers: Vec<Arc<dyn TranslateProvider>>,
        dictionary: Arc<dyn DictionaryLookup>,
    ) -> Self {
        Self {
            client,
            providers,
            dictionary,
            failed_until: Mutex::new(HashMap::new()),
        }
    }

    /// 翻译入口：自动选择「查词 + 翻译并行」或「仅翻译」。
    ///
    /// 查词分流规则（`dictionary_query` 命中时）：
    /// - 词典 Ok 且翻译 Ok：译文/provider/detected 取翻译，附加词典字段；
    /// - 词典 Ok 且翻译全失败：返回 Ok，`provider = "dictionary"`、`translated = ""`；
    /// - 词典无数据且翻译 Ok：返回翻译结果（无词典字段）；
    /// - 两者都失败：返回翻译错误。
    pub async fn translate(&self, input: TranslateInput) -> AppResult<TranslateResult> {
        let original = input.original.trim().to_string();
        if original.is_empty() {
            return Err(AppError::InvalidInput("没有可翻译的文本".into()));
        }
        // 调用方通常已传入归一化文本；这里再做一次防御性归一化（幂等）。
        let normalized = if input.normalized.trim().is_empty() {
            normalize_text(&original)
        } else {
            normalize_text(&input.normalized)
        };
        let target_lang = input.target_lang.clone();
        let preferred = input.preferred.as_deref();
        let libre_url = input.libre_url.as_deref();

        if let Some(word) = dictionary_query(&normalized) {
            // 查词模式：词典与翻译链路并行，缩短等待时间。
            let (dictionary_result, chain_result) = tokio::join!(
                self.dictionary.lookup(&word),
                self.translate_via_chain(&original, &target_lang, preferred, libre_url)
            );

            if let Ok(entry) = dictionary_result {
                let (phonetic, audio_url, definitions, examples) = dictionary_fields(&entry);
                let result = match chain_result {
                    Ok(outcome) => TranslateResult {
                        original,
                        detected_lang: outcome.translation.detected_lang,
                        target_lang,
                        translated: outcome.translation.translated,
                        provider: outcome.provider.to_string(),
                        cached: false,
                        word_mode: true,
                        phonetic,
                        audio_url,
                        definitions,
                        examples,
                        notice: outcome.notice,
                    },
                    // 翻译源全部不可用，但词典有数据：返回词典兜底结果而不是整体失败。
                    Err(_) => TranslateResult {
                        original,
                        detected_lang: "en".to_string(),
                        target_lang,
                        translated: String::new(),
                        provider: "dictionary".to_string(),
                        cached: false,
                        word_mode: true,
                        phonetic,
                        audio_url,
                        definitions,
                        examples,
                        notice: Some("翻译源暂不可用，仅显示词典释义".to_string()),
                    },
                };
                return Ok(result);
            }

            // 词典没有该词条：有翻译结果就返回翻译结果，否则抛出翻译链路的错误。
            let outcome = chain_result?;
            let mut result = chain_outcome_to_result(original, target_lang, outcome);
            // 查词分流已命中（单词/短语模式），只是词典无数据、译文来自翻译源。
            result.word_mode = true;
            return Ok(result);
        }

        // 非查词模式：只走翻译链路。
        let outcome = self
            .translate_via_chain(&original, &target_lang, preferred, libre_url)
            .await?;
        Ok(chain_outcome_to_result(original, target_lang, outcome))
    }

    /// 按请求桶重排链路并按顺序调用，失败自动降级；全部失败返回友好错误。
    ///
    /// 冷却规则：某源失败后冷却 45 秒；后续请求里冷却中的源会被跳过，
    /// 除非它是用户显式指定的首选源（`google`/`bing`/`mymemory`/`libre` 桶）。
    /// `auto`/`fallback` 桶没有明确的首选源，冷却中的源一律跳过。
    async fn translate_via_chain(
        &self,
        original: &str,
        target_lang: &str,
        preferred: Option<&str>,
        libre_url: Option<&str>,
    ) -> AppResult<ChainOutcome> {
        let bucket = provider_bucket(preferred);
        // 只有显式指定了某个具体翻译源时才在冷却期仍然重试它。
        let explicit_preferred: Option<&'static str> = match bucket {
            "bingcn" | "google" | "bing" | "mymemory" | "libre" => Some(bucket),
            _ => None,
        };
        let chain = self.build_chain(bucket, libre_url);

        // 若链上全部 provider 都处于冷却期，视为用户主动重试：清除链上全部冷却记录后照常尝试，
        // 解决 auto/fallback 桶全冷却后点「重试」既不报错也不发任何请求的问题。
        if !chain.is_empty()
            && chain
                .iter()
                .all(|provider| self.is_cooling_down(provider.id()))
        {
            for provider in &chain {
                self.clear_failure(provider.id());
            }
        }

        // 本次请求中已不可用的源（冷却跳过 + 调用失败），用于生成降级提示。
        let mut unavailable: Vec<String> = Vec::new();
        // 本次请求实际调用并失败的源，用于「全部失败」提示。
        let mut attempted: Vec<String> = Vec::new();
        // 本次请求因冷却而跳过（未发起请求）的源，用于「全部失败」提示。
        let mut skipped: Vec<String> = Vec::new();
        let mut last_error: Option<AppError> = None;

        for provider in chain.iter() {
            let id = provider.id();
            let display = provider_display_name(id);

            // 冷却中的源：不是用户显式首选时跳过，不发起网络请求。
            if explicit_preferred != Some(id) && self.is_cooling_down(id) {
                push_unique(&mut skipped, &display);
                push_unique(&mut unavailable, &display);
                continue;
            }

            match provider.translate(original, target_lang).await {
                Ok(translation) => {
                    self.clear_failure(id);
                    let notice = if unavailable.is_empty() {
                        None
                    } else {
                        Some(format!(
                            "{} 暂不可用，已切换至 {}",
                            unavailable.join("、"),
                            display
                        ))
                    };
                    return Ok(ChainOutcome {
                        translation,
                        provider: id,
                        notice,
                    });
                }
                Err(err) => {
                    self.mark_failed(id);
                    push_unique(&mut attempted, &display);
                    push_unique(&mut unavailable, &display);
                    last_error = Some(err);
                }
            }
        }

        // 全部失败：分别列出实际尝试过的源与因冷却跳过的源。
        let mut parts: Vec<String> = Vec::new();
        if !attempted.is_empty() {
            parts.push(format!("已尝试：{}", attempted.join("、")));
        }
        if !skipped.is_empty() {
            parts.push(format!("冷却跳过：{}", skipped.join("、")));
        }
        let detail = if parts.is_empty() {
            "翻译源".to_string()
        } else {
            parts.join("；")
        };
        let mut message = format!("所有翻译源都未能返回结果（{detail}），请检查网络连接后重试。");
        if let Some(err) = last_error {
            message.push_str(&format!("最后错误：{err}"));
        }
        Err(AppError::Translate(message))
    }

    /// 构造本次请求的实际调用链路：
    /// 1. 若 `libre_url` 非空且尚未有 libre provider，则按需创建一个 LibreTranslate provider；
    /// 2. 按 `chain_order(bucket)` 重排已知 provider；
    /// 3. 未出现在优先级列表中的 provider（mock/自定义源）按原顺序追加到末尾。
    fn build_chain(
        &self,
        bucket: &str,
        libre_url: Option<&str>,
    ) -> Vec<Arc<dyn TranslateProvider>> {
        let mut base: Vec<Arc<dyn TranslateProvider>> = self.providers.clone();

        // 说明：生产环境的 `providers` 不包含 libre，libre 仅在用户配置了有效地址时按需加入；
        // 单测可通过 `new_for_test` 注入 mock 的 libre provider。
        let libre_url = libre_url.map(str::trim).filter(|url| !url.is_empty());
        if let Some(url) = libre_url {
            let already_registered = base.iter().any(|provider| provider.id() == "libre");
            if !already_registered {
                match libre::LibreTranslateProvider::new(self.client.clone(), url) {
                    Ok(provider) => base.push(Arc::new(provider)),
                    Err(_) => {
                        // 地址无效时忽略自定义源，继续使用内置免费源（不影响主流程）。
                    }
                }
            }
        }

        // fallback 桶：链路中存在 LibreTranslate（用户配置了 URL 或注入了 mock）时优先使用；
        // 否则保持 Bing 中国第一（国内优先）。
        const FALLBACK_WITH_LIBRE: &[&str] = &["libre", "bingcn", "mymemory", "google", "bing"];
        let priority: &[&str] =
            if bucket == "fallback" && base.iter().any(|provider| provider.id() == "libre") {
                FALLBACK_WITH_LIBRE
            } else {
                chain_order(bucket)
            };
        let mut ordered: Vec<Arc<dyn TranslateProvider>> = Vec::with_capacity(base.len());
        let mut used = vec![false; base.len()];
        for id in priority {
            if let Some((index, provider)) = base
                .iter()
                .enumerate()
                .find(|(index, provider)| !used[*index] && provider.id() == *id)
            {
                used[index] = true;
                ordered.push(Arc::clone(provider));
            }
        }
        // 追加未在优先级列表中的 provider（如单测注入的自定义 mock），保持原顺序。
        for (index, provider) in base.iter().enumerate() {
            if !used[index] {
                ordered.push(Arc::clone(provider));
            }
        }
        ordered
    }

    /// 该翻译源是否处于失败冷却期。
    fn is_cooling_down(&self, id: &'static str) -> bool {
        let now = Instant::now();
        match self.failed_until.lock() {
            Ok(guard) => guard.get(id).map(|until| *until > now).unwrap_or(false),
            // 锁中毒时保守处理：不跳过，仍然尝试调用。
            Err(_) => false,
        }
    }

    /// 记录某翻译源失败，冷却 45 秒。
    fn mark_failed(&self, id: &'static str) {
        if let Ok(mut guard) = self.failed_until.lock() {
            guard.insert(id, Instant::now() + FAIL_COOLDOWN);
        }
    }

    /// 翻译源成功后清除冷却记录。
    fn clear_failure(&self, id: &'static str) {
        if let Ok(mut guard) = self.failed_until.lock() {
            guard.remove(id);
        }
    }
}

/// 网表去重追加（保持首次出现顺序）。
fn push_unique(list: &mut Vec<String>, value: &str) {
    if !list.iter().any(|item| item == value) {
        list.push(value.to_string());
    }
}

/// 词典条目可选字段元组：依次为音标、发音音频 URL、释义列表、例句列表。
type DictionaryFields = (
    Option<String>,
    Option<String>,
    Option<Vec<Definition>>,
    Option<Vec<String>>,
);

/// 提取词典条目中的可选字段（空的 definitions/examples 不输出，按契约省略）。
fn dictionary_fields(entry: &DictionaryEntry) -> DictionaryFields {
    let definitions = if entry.definitions.is_empty() {
        None
    } else {
        Some(entry.definitions.clone())
    };
    let examples = if entry.examples.is_empty() {
        None
    } else {
        Some(entry.examples.clone())
    };
    (
        entry.phonetic.clone(),
        entry.audio_url.clone(),
        definitions,
        examples,
    )
}

/// 把翻译链路的成功结果转换为对外结果（非查词模式，不带词典字段）。
fn chain_outcome_to_result(
    original: String,
    target_lang: String,
    outcome: ChainOutcome,
) -> TranslateResult {
    TranslateResult {
        original,
        detected_lang: outcome.translation.detected_lang,
        target_lang,
        translated: outcome.translation.translated,
        provider: outcome.provider.to_string(),
        cached: false,
        word_mode: false,
        phonetic: None,
        audio_url: None,
        definitions: None,
        examples: None,
        notice: outcome.notice,
    }
}

/// 缓存感知的翻译入口（命令层调用）。
///
/// 流程：校验文本 → 归一化 → 计算请求桶缓存键 → 查 SQLite 缓存（命中直接返回并置
/// `cached = true`）→ 未命中则请求翻译链路 → 写入缓存（`provider` 列存请求桶，
/// `result_json` 中 `cached = false`）→ 返回结果。
///
/// 注意：所有 DB 方法都在同步调用内部完成加锁/解锁，`await` 期间不持有 `MutexGuard`。
pub async fn translate_with_cache(
    db: &Db,
    translator: &Translator,
    text: &str,
    target_lang: &str,
    preferred: Option<&str>,
    libre_url: Option<&str>,
) -> AppResult<TranslateResult> {
    let original = text.trim();
    if original.is_empty() {
        return Err(AppError::InvalidInput("没有可翻译的文本".into()));
    }
    if original.chars().count() > MAX_TRANSLATE_CHARS {
        return Err(AppError::InvalidInput("选区过长，请分段翻译".into()));
    }
    let original = original.to_string();
    let normalized = normalize_text(&original);
    let bucket = provider_bucket(preferred);
    let key = cache_key(&normalized, target_lang, bucket);

    // 1. 查缓存：命中且 JSON 可解析则直接返回；解析失败或读取失败按未命中处理，不阻断翻译。
    match db.get_translation_cache(&key) {
        Ok(Some(row)) => {
            if let Ok(mut cached) = serde_json::from_str::<TranslateResult>(&row.result_json) {
                cached.cached = true;
                cached.original = original;
                cached.target_lang = target_lang.to_string();
                // 旧缓存里可能残留降级提示；命中缓存时一律不再展示旧提示。
                cached.notice = None;
                return Ok(cached);
            }
        }
        Ok(None) => {}
        Err(err) => {
            // 缓存读取失败（如数据库锁/IO 异常）只记录日志，降级为未命中继续翻译。
            eprintln!("[LumiRead] 读取翻译缓存失败 {key}：{err}");
        }
    }

    // 2. 未命中：调用翻译链路。
    let input = TranslateInput {
        original: original.clone(),
        normalized: normalized.clone(),
        target_lang: target_lang.to_string(),
        preferred: preferred.map(str::to_string),
        libre_url: libre_url.map(str::to_string),
    };
    let mut result = translator.translate(input).await?;
    result.cached = false;

    // 3. 词典兜底结果（无译文）不写缓存：一次翻译源故障不应把「仅词典释义」永久固化。
    if result.provider == "dictionary" || result.translated.trim().is_empty() {
        return Ok(result);
    }

    // 4. 写缓存：provider 列写请求桶；result_json 中 cached 固定为 false、notice 清空
    //    （降级提示只属于本次请求，避免命中缓存后一直显示旧的「暂不可用」提示）。
    let mut to_store = result.clone();
    to_store.cached = false;
    to_store.notice = None;
    match serde_json::to_string(&to_store) {
        Ok(result_json) => {
            let entry = TranslationCacheEntry {
                cache_key: key.clone(),
                source_text: normalized,
                source_lang: result.detected_lang.clone(),
                target_lang: target_lang.to_string(),
                provider: bucket.to_string(),
                result_json,
                created_at: crate::db::now_millis(),
            };
            if let Err(err) = db.put_translation_cache(&entry) {
                // 缓存写失败只记录日志，本次翻译结果仍正常返回。
                eprintln!("[LumiRead] 写入翻译缓存失败 {}：{err}", entry.cache_key);
            }
        }
        Err(err) => {
            // 序列化失败理论上不会发生；同样只记录日志，不阻断结果返回。
            eprintln!("[LumiRead] 序列化翻译缓存失败 {key}：{err}");
        }
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::error::AppError;

    // ------------------------------ 测试替身 ------------------------------

    /// 可编程的 mock 翻译源：按队列依次返回失败/成功，队列用尽后按 `default_ok` 行为。
    struct MockProvider {
        id: &'static str,
        /// 队列项：`Some(err)` 表示本次调用失败，`None` 表示本次调用成功。
        outcomes: Mutex<VecDeque<Option<AppError>>>,
        /// 队列用尽后默认成功还是失败。
        default_ok: bool,
        calls: AtomicUsize,
    }

    impl MockProvider {
        fn with_outcomes(
            id: &'static str,
            outcomes: Vec<Option<AppError>>,
            default_ok: bool,
        ) -> Self {
            Self {
                id,
                outcomes: Mutex::new(outcomes.into()),
                default_ok,
                calls: AtomicUsize::new(0),
            }
        }

        /// 始终成功。
        fn ok(id: &'static str) -> Self {
            Self::with_outcomes(id, Vec::new(), true)
        }

        /// 始终失败。
        fn fail(id: &'static str) -> Self {
            Self::with_outcomes(id, Vec::new(), false)
        }

        /// 首次调用失败，之后成功。
        fn fail_then_ok(id: &'static str) -> Self {
            Self::with_outcomes(
                id,
                vec![Some(AppError::Translate(format!("{id} 模拟失败")))],
                true,
            )
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl TranslateProvider for MockProvider {
        fn id(&self) -> &'static str {
            self.id
        }

        async fn translate(&self, text: &str, target_lang: &str) -> AppResult<ProviderTranslation> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let planned = {
                let mut queue = self
                    .outcomes
                    .lock()
                    .map_err(|_| AppError::Translate("mock 队列锁已失效".into()))?;
                queue.pop_front()
            };
            match planned {
                Some(Some(err)) => Err(err),
                Some(None) => Ok(self.success(text, target_lang)),
                None => {
                    if self.default_ok {
                        Ok(self.success(text, target_lang))
                    } else {
                        Err(AppError::Translate(format!("[{}] 模拟失败", self.id)))
                    }
                }
            }
        }
    }

    impl MockProvider {
        fn success(&self, text: &str, target_lang: &str) -> ProviderTranslation {
            ProviderTranslation {
                translated: format!("[{0}] {1}->{2}", self.id, normalize_text(text), target_lang),
                detected_lang: "en".to_string(),
            }
        }
    }

    /// mock 词典：`entry` 为 `Some` 时返回该词条，否则返回 `NotFound`。
    struct MockDictionary {
        entry: Option<DictionaryEntry>,
        calls: AtomicUsize,
    }

    impl MockDictionary {
        fn ok(entry: DictionaryEntry) -> Self {
            Self {
                entry: Some(entry),
                calls: AtomicUsize::new(0),
            }
        }

        fn missing() -> Self {
            Self {
                entry: None,
                calls: AtomicUsize::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl DictionaryLookup for MockDictionary {
        async fn lookup(&self, word: &str) -> AppResult<DictionaryEntry> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match &self.entry {
                Some(entry) => Ok(entry.clone()),
                None => Err(AppError::NotFound(word.to_string())),
            }
        }
    }

    fn arc_provider(provider: Arc<MockProvider>) -> Arc<dyn TranslateProvider> {
        provider
    }

    fn arc_dictionary(dictionary: Arc<MockDictionary>) -> Arc<dyn DictionaryLookup> {
        dictionary
    }

    /// 用 mock 组装一个测试用 Translator。
    fn build_translator(
        providers: &[Arc<MockProvider>],
        dictionary: Arc<MockDictionary>,
    ) -> Translator {
        let arcs: Vec<Arc<dyn TranslateProvider>> = providers
            .iter()
            .map(|provider| arc_provider(Arc::clone(provider)))
            .collect();
        Translator::new_for_test(reqwest::Client::new(), arcs, arc_dictionary(dictionary))
    }

    fn sample_entry() -> DictionaryEntry {
        DictionaryEntry {
            phonetic: Some("/həˈloʊ/".to_string()),
            audio_url: Some("https://example.com/hello.mp3".to_string()),
            definitions: vec![Definition {
                part_of_speech: "noun".to_string(),
                meaning: "A greeting.".to_string(),
                example: Some("Hello there!".to_string()),
            }],
            examples: vec!["Hello there!".to_string()],
        }
    }

    /// 构造一次翻译请求输入（原文 trim + 归一化）。
    fn make_input(text: &str, target: &str, preferred: Option<&str>) -> TranslateInput {
        let original = text.trim().to_string();
        let normalized = normalize_text(&original);
        TranslateInput {
            original,
            normalized,
            target_lang: target.to_string(),
            preferred: preferred.map(str::to_string),
            libre_url: None,
        }
    }

    /// 长句：不会触发英文词典查询。
    const LONG_SENTENCE: &str = "The quick brown fox jumps over the lazy dog.";

    // ------------------------------ 桶 / 展示名 / 链路顺序 ------------------------------

    #[test]
    fn provider_bucket_maps_known_and_unknown_values() {
        assert_eq!(provider_bucket(None), "auto");
        assert_eq!(provider_bucket(Some("")), "auto");
        assert_eq!(provider_bucket(Some("   ")), "auto");
        assert_eq!(provider_bucket(Some("auto")), "auto");
        assert_eq!(provider_bucket(Some("bingcn")), "bingcn");
        assert_eq!(provider_bucket(Some(" BingCN ")), "bingcn");
        assert_eq!(provider_bucket(Some(" Google ")), "google");
        assert_eq!(provider_bucket(Some("BING")), "bing");
        assert_eq!(provider_bucket(Some("mymemory")), "mymemory");
        assert_eq!(provider_bucket(Some("Libre")), "libre");
        assert_eq!(provider_bucket(Some("fallback")), "fallback");
        assert_eq!(provider_bucket(Some("unknown-provider")), "auto");
    }

    #[test]
    fn provider_display_name_maps_ids() {
        assert_eq!(provider_display_name("bingcn"), "Bing 中国");
        assert_eq!(provider_display_name("google"), "Google");
        assert_eq!(provider_display_name("bing"), "Bing");
        assert_eq!(provider_display_name("mymemory"), "MyMemory");
        assert_eq!(provider_display_name("libre"), "LibreTranslate");
        assert_eq!(provider_display_name("dictionary"), "词典");
        assert_eq!(provider_display_name("custom"), "custom");
    }

    #[test]
    fn chain_order_prefers_bucket_provider() {
        assert_eq!(
            chain_order("auto"),
            &["bingcn", "google", "bing", "mymemory", "libre"][..]
        );
        assert_eq!(
            chain_order("google"),
            &["google", "bingcn", "bing", "mymemory", "libre"][..]
        );
        assert_eq!(
            chain_order("bingcn"),
            &["bingcn", "mymemory", "google", "bing", "libre"][..]
        );
        assert_eq!(
            chain_order("bing"),
            &["bing", "bingcn", "google", "mymemory", "libre"][..]
        );
        assert_eq!(
            chain_order("mymemory"),
            &["mymemory", "bingcn", "google", "bing", "libre"][..]
        );
        assert_eq!(
            chain_order("libre"),
            &["libre", "bingcn", "google", "bing", "mymemory"][..]
        );
        assert_eq!(
            chain_order("fallback"),
            &["bingcn", "mymemory", "libre", "google", "bing"][..]
        );
        assert_eq!(
            chain_order("unknown"),
            &["bingcn", "google", "bing", "mymemory", "libre"][..]
        );
    }

    #[test]
    fn build_chain_orders_providers_by_bucket_and_libre_url() {
        let google = Arc::new(MockProvider::ok("google"));
        let bing = Arc::new(MockProvider::ok("bing"));
        let translator = build_translator(&[google, bing], Arc::new(MockDictionary::missing()));
        let ids = |chain: Vec<Arc<dyn TranslateProvider>>| -> Vec<&'static str> {
            chain.iter().map(|provider| provider.id()).collect()
        };

        // 没有 libre_url 时不应出现 libre。
        assert_eq!(
            ids(translator.build_chain("auto", None)),
            vec!["google", "bing"]
        );
        assert_eq!(
            ids(translator.build_chain("auto", Some("   "))),
            vec!["google", "bing"]
        );
        // 未知桶按 auto 顺序。
        assert_eq!(
            ids(translator.build_chain("unknown", None)),
            vec!["google", "bing"]
        );
        // 偏好 bing：bing 排到最前。
        assert_eq!(
            ids(translator.build_chain("bing", None)),
            vec!["bing", "google"]
        );
        // 偏好 mymemory（未注册）：退化为 google、bing 的原相对顺序。
        assert_eq!(
            ids(translator.build_chain("mymemory", None)),
            vec!["google", "bing"]
        );

        // 配置了合法 libre_url 时按需加入 libretranslate。
        assert_eq!(
            ids(translator.build_chain("auto", Some("https://libre.example/"))),
            vec!["google", "bing", "libre"]
        );
        assert_eq!(
            ids(translator.build_chain("libre", Some("https://libre.example"))),
            vec!["libre", "google", "bing"]
        );
        // fallback 顺序：mymemory（未注册）→ libre → google → bing。
        assert_eq!(
            ids(translator.build_chain("fallback", Some("https://libre.example"))),
            vec!["libre", "google", "bing"]
        );
        // 无效地址被忽略，不加入链路。
        assert_eq!(
            ids(translator.build_chain("auto", Some("not-a-url"))),
            vec!["google", "bing"]
        );
    }

    #[test]
    fn custom_provider_not_in_priority_list_is_appended() {
        let google = Arc::new(MockProvider::ok("google"));
        let custom = Arc::new(MockProvider::ok("custom"));
        let translator = build_translator(&[google, custom], Arc::new(MockDictionary::missing()));
        let ids: Vec<&'static str> = translator
            .build_chain("auto", None)
            .iter()
            .map(|provider| provider.id())
            .collect();
        assert_eq!(ids, vec!["google", "custom"]);
    }

    #[test]
    fn production_constructs_expected_providers_without_network() {
        let translator = Translator::production().expect("生产翻译器应构造成功");
        let ids: Vec<&'static str> = translator.providers.iter().map(|p| p.id()).collect();
        assert_eq!(
            ids,
            vec!["bingcn", "google", "bing", "mymemory"],
            "生产链路应注册 bingcn、google、bing、mymemory"
        );
        let cooldowns = translator.failed_until.lock().expect("冷却表锁应正常");
        assert!(cooldowns.is_empty(), "新构造的编排器不应有冷却记录");
    }

    #[test]
    fn build_chain_puts_bingcn_first_for_auto_and_bingcn_buckets() {
        let bingcn = Arc::new(MockProvider::ok("bingcn"));
        let google = Arc::new(MockProvider::ok("google"));
        let bing = Arc::new(MockProvider::ok("bing"));
        let mymemory = Arc::new(MockProvider::ok("mymemory"));
        let translator = build_translator(
            &[
                Arc::clone(&google),
                Arc::clone(&bing),
                Arc::clone(&mymemory),
                Arc::clone(&bingcn),
            ],
            Arc::new(MockDictionary::missing()),
        );
        let ids = |chain: Vec<Arc<dyn TranslateProvider>>| -> Vec<&'static str> {
            chain.iter().map(|provider| provider.id()).collect()
        };
        // auto：国内源排最前。
        assert_eq!(
            ids(translator.build_chain("auto", None)),
            vec!["bingcn", "google", "bing", "mymemory"]
        );
        // 显式 bingcn 桶：bingcn → mymemory → google → bing。
        assert_eq!(
            ids(translator.build_chain("bingcn", None)),
            vec!["bingcn", "mymemory", "google", "bing"]
        );
        // 显式 google 桶仍把 google 放最前，bingcn 作为次选。
        assert_eq!(
            ids(translator.build_chain("google", None)),
            vec!["google", "bingcn", "bing", "mymemory"]
        );
        // fallback（无 libre）：bingcn 第一。
        assert_eq!(
            ids(translator.build_chain("fallback", None)),
            vec!["bingcn", "mymemory", "google", "bing"]
        );
    }

    #[tokio::test]
    async fn auto_request_uses_bingcn_first_when_registered() {
        let bingcn = Arc::new(MockProvider::ok("bingcn"));
        let google = Arc::new(MockProvider::ok("google"));
        let translator = build_translator(
            &[Arc::clone(&google), Arc::clone(&bingcn)],
            Arc::new(MockDictionary::missing()),
        );
        let result = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", None))
            .await
            .expect("auto 应翻译成功");
        assert_eq!(result.provider, "bingcn", "auto 链应优先命中国内源 bingcn");
        assert_eq!(bingcn.calls(), 1);
        assert_eq!(google.calls(), 0, "bingcn 成功时不应再调用 google");
        assert_eq!(result.notice, None);
    }

    #[tokio::test]
    async fn bingcn_failure_falls_back_with_display_name_notice() {
        let bingcn = Arc::new(MockProvider::fail("bingcn"));
        let mymemory = Arc::new(MockProvider::ok("mymemory"));
        let translator = build_translator(
            &[Arc::clone(&bingcn), Arc::clone(&mymemory)],
            Arc::new(MockDictionary::missing()),
        );
        let result = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", Some("bingcn")))
            .await
            .expect("bingcn 失败后应降级到 mymemory");
        assert_eq!(result.provider, "mymemory");
        assert_eq!(
            result.notice.as_deref(),
            Some("Bing 中国 暂不可用，已切换至 MyMemory"),
            "降级提示应含国内源展示名「Bing 中国」"
        );
    }

    // ------------------------------ 编排：降级 / 全失败 / 冷却 ------------------------------

    #[tokio::test]
    async fn preferred_provider_is_tried_first() {
        let google = Arc::new(MockProvider::ok("google"));
        let bing = Arc::new(MockProvider::ok("bing"));
        let mymemory = Arc::new(MockProvider::ok("mymemory"));
        let translator = build_translator(
            &[
                Arc::clone(&google),
                Arc::clone(&bing),
                Arc::clone(&mymemory),
            ],
            Arc::new(MockDictionary::missing()),
        );

        let result = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", Some("mymemory")))
            .await
            .expect("应翻译成功");
        assert_eq!(result.provider, "mymemory");
        assert_eq!(mymemory.calls(), 1);
        assert_eq!(google.calls(), 0);
        assert_eq!(bing.calls(), 0);
        assert_eq!(result.notice, None, "首选即成功不应有降级提示");
        assert_eq!(result.target_lang, "zh-CN");
        assert!(!result.cached);
        assert!(!result.word_mode, "长句非查词模式 word_mode 应为 false");
    }

    #[tokio::test]
    async fn google_preferred_bucket_with_auto_order_uses_bucket() {
        // 请求桶为 google 时，即使 provider 列表顺序不同也应先调用 google。
        let bing = Arc::new(MockProvider::ok("bing"));
        let google = Arc::new(MockProvider::ok("google"));
        let translator = build_translator(&[bing, google], Arc::new(MockDictionary::missing()));
        let result = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", Some("google")))
            .await
            .expect("应翻译成功");
        assert_eq!(result.provider, "google");
        assert_eq!(result.notice, None);
    }

    #[tokio::test]
    async fn fallback_bucket_prefers_mymemory() {
        let google = Arc::new(MockProvider::ok("google"));
        let bing = Arc::new(MockProvider::ok("bing"));
        let mymemory = Arc::new(MockProvider::ok("mymemory"));
        let translator = build_translator(
            &[
                Arc::clone(&google),
                Arc::clone(&bing),
                Arc::clone(&mymemory),
            ],
            Arc::new(MockDictionary::missing()),
        );
        let result = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", Some("fallback")))
            .await
            .expect("应翻译成功");
        assert_eq!(result.provider, "mymemory");
        assert_eq!(google.calls(), 0);
        assert_eq!(bing.calls(), 0);
    }

    #[tokio::test]
    async fn first_provider_failure_falls_back_to_next_with_notice() {
        let google = Arc::new(MockProvider::fail_then_ok("google"));
        let bing = Arc::new(MockProvider::ok("bing"));
        let mymemory = Arc::new(MockProvider::ok("mymemory"));
        let translator = build_translator(
            &[
                Arc::clone(&google),
                Arc::clone(&bing),
                Arc::clone(&mymemory),
            ],
            Arc::new(MockDictionary::missing()),
        );

        let result = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", None))
            .await
            .expect("次选应成功");
        assert_eq!(result.provider, "bing", "首选失败后应使用次选 bing");
        assert_eq!(result.translated, format!("[bing] {LONG_SENTENCE}->zh-CN"));
        assert_eq!(result.detected_lang, "en");
        assert_eq!(
            result.notice.as_deref(),
            Some("Google 暂不可用，已切换至 Bing"),
            "降级提示应包含失败源与成功源的展示名"
        );
        assert_eq!(google.calls(), 1);
        assert_eq!(bing.calls(), 1);
        assert_eq!(mymemory.calls(), 0, "次选成功后不应继续尝试后续源");
    }

    #[tokio::test]
    async fn skipped_cooled_provider_and_failed_provider_both_listed_in_notice() {
        // google：第一次调用成功（bing 首选时），第二次调用失败（auto 请求时）。
        let google = Arc::new(MockProvider::with_outcomes(
            "google",
            vec![None, Some(AppError::Translate("google 模拟失败".into()))],
            true,
        ));
        // bing：始终失败。
        let bing = Arc::new(MockProvider::fail("bing"));
        let mymemory = Arc::new(MockProvider::ok("mymemory"));
        let translator = build_translator(
            &[
                Arc::clone(&google),
                Arc::clone(&bing),
                Arc::clone(&mymemory),
            ],
            Arc::new(MockDictionary::missing()),
        );

        // 第一次：显式选择 bing → bing 失败进入冷却 → google 成功。
        let first = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", Some("bing")))
            .await
            .expect("bing 失败后应降级到 google 成功");
        assert_eq!(first.provider, "google");
        assert_eq!(
            first.notice.as_deref(),
            Some("Bing 暂不可用，已切换至 Google")
        );
        assert_eq!(bing.calls(), 1);
        assert_eq!(google.calls(), 1);

        // 第二次 auto：google 失败（本轮失败）→ bing 冷却被跳过 → mymemory 成功。
        let result = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", None))
            .await
            .expect("应降级到 mymemory 成功");
        assert_eq!(result.provider, "mymemory");
        assert_eq!(
            result.notice.as_deref(),
            Some("Google、Bing 暂不可用，已切换至 MyMemory")
        );
        assert_eq!(google.calls(), 2);
        assert_eq!(bing.calls(), 1, "冷却中的 bing 不应被再次调用");
        assert_eq!(mymemory.calls(), 1);
    }

    #[tokio::test]
    async fn all_providers_failing_returns_friendly_error() {
        let google = Arc::new(MockProvider::fail("google"));
        let bing = Arc::new(MockProvider::fail("bing"));
        let mymemory = Arc::new(MockProvider::fail("mymemory"));
        let translator = build_translator(
            &[
                Arc::clone(&google),
                Arc::clone(&bing),
                Arc::clone(&mymemory),
            ],
            Arc::new(MockDictionary::missing()),
        );

        let err = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", None))
            .await
            .expect_err("全部失败应返回错误");
        assert_eq!(err.kind(), "translate");
        let message = err.to_string();
        assert!(
            message.contains("所有翻译源都未能返回结果"),
            "应给出友好总提示：{message}"
        );
        assert!(
            message.contains("Google、Bing、MyMemory"),
            "应列出实际尝试的源：{message}"
        );
        assert!(
            message.contains("请检查网络连接后重试"),
            "应给出解决建议：{message}"
        );
        assert!(message.contains("最后错误"), "可附最后错误简述：{message}");
        assert_eq!(google.calls(), 1);
        assert_eq!(bing.calls(), 1);
        assert_eq!(mymemory.calls(), 1);
    }

    #[tokio::test]
    async fn cooldown_skips_failed_provider_on_next_auto_request() {
        let google = Arc::new(MockProvider::fail_then_ok("google"));
        let bing = Arc::new(MockProvider::ok("bing"));
        let translator = build_translator(
            &[Arc::clone(&google), Arc::clone(&bing)],
            Arc::new(MockDictionary::missing()),
        );

        // 第一次：google 失败 → bing 成功。
        let first = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", None))
            .await
            .expect("第一次应降级到 bing 成功");
        assert_eq!(first.provider, "bing");
        assert_eq!(google.calls(), 1);
        assert_eq!(bing.calls(), 1);

        // 第二次（auto 桶）：google 处于冷却，直接跳过，不再调用。
        let second = translator
            .translate(make_input(
                "Another completely different long sentence for testing.",
                "zh-CN",
                None,
            ))
            .await
            .expect("第二次应直接使用 bing");
        assert_eq!(second.provider, "bing");
        assert_eq!(google.calls(), 1, "冷却期内不应再次调用 google");
        assert_eq!(bing.calls(), 2);
        assert_eq!(
            second.notice.as_deref(),
            Some("Google 暂不可用，已切换至 Bing"),
            "跳过冷却中的源也应给出提示"
        );
    }

    #[tokio::test]
    async fn explicit_preferred_provider_is_retried_while_cooling() {
        // 用户显式选择 google 时，即使它在冷却期也应再试（避免卡在次选上无法恢复）。
        let google = Arc::new(MockProvider::fail("google"));
        let bing = Arc::new(MockProvider::ok("bing"));
        let translator = build_translator(
            &[Arc::clone(&google), Arc::clone(&bing)],
            Arc::new(MockDictionary::missing()),
        );

        let first = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", Some("google")))
            .await
            .expect("应降级到 bing 成功");
        assert_eq!(first.provider, "bing");
        assert_eq!(google.calls(), 1);
        assert_eq!(bing.calls(), 1);
        assert_eq!(
            first.notice.as_deref(),
            Some("Google 暂不可用，已切换至 Bing")
        );

        let second = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", Some("google")))
            .await
            .expect("显式首选仍应被重试");
        assert_eq!(google.calls(), 2, "显式首选在冷却期也应重试");
        assert_eq!(bing.calls(), 2);
        assert_eq!(second.provider, "bing");
    }

    #[tokio::test]
    async fn all_providers_cooling_clears_cooldown_and_retries() {
        // 只有 google 一个源且一直失败：第一次失败后冷却；第二次 auto 请求检测到链上全冷却，
        // 视为用户主动重试 → 清除冷却并重新请求，而不是一个请求都不发。
        let google = Arc::new(MockProvider::fail("google"));
        let translator =
            build_translator(&[Arc::clone(&google)], Arc::new(MockDictionary::missing()));

        let first = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", None))
            .await
            .expect_err("首次失败应报错");
        assert!(first.to_string().contains("Google"));
        assert_eq!(google.calls(), 1);

        let second = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", None))
            .await
            .expect_err("全冷却重试仍失败应报错");
        assert_eq!(
            google.calls(),
            2,
            "全部处于冷却时再次调用应清除冷却并重新请求"
        );
        let message = second.to_string();
        assert!(message.contains("所有翻译源都未能返回结果"), "{message}");
        assert!(
            message.contains("已尝试：Google"),
            "应列出实际尝试的源：{message}"
        );
    }

    #[tokio::test]
    async fn all_cooling_fallback_bucket_retries_every_provider() {
        // 两个源都失败进入冷却后，再次 fallback 请求应清除全部冷却并重试两个源。
        let google = Arc::new(MockProvider::fail("google"));
        let bing = Arc::new(MockProvider::fail("bing"));
        let translator = build_translator(
            &[Arc::clone(&google), Arc::clone(&bing)],
            Arc::new(MockDictionary::missing()),
        );

        let _first = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", Some("fallback")))
            .await
            .expect_err("首次全失败应报错");
        assert_eq!(google.calls(), 1);
        assert_eq!(bing.calls(), 1);

        let second = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", Some("fallback")))
            .await
            .expect_err("全冷却后重试仍失败应报错");
        assert_eq!(google.calls(), 2, "fallback 全冷却后重试应重新调用 Google");
        assert_eq!(bing.calls(), 2, "fallback 全冷却后重试应重新调用 Bing");
        let message = second.to_string();
        assert!(message.contains("已尝试：Google、Bing"), "{message}");
        assert!(
            !message.contains("冷却跳过"),
            "全冷却已清除，不应出现冷却跳过：{message}"
        );
    }

    #[tokio::test]
    async fn mixed_skipped_and_failed_providers_are_listed_in_error() {
        // google：首次（bing 首选时）成功，第二次（auto）失败。
        let google = Arc::new(MockProvider::with_outcomes(
            "google",
            vec![None, Some(AppError::Translate("google 模拟失败".into()))],
            true,
        ));
        let bing = Arc::new(MockProvider::fail("bing"));
        let mymemory = Arc::new(MockProvider::fail("mymemory"));
        let translator = build_translator(
            &[
                Arc::clone(&google),
                Arc::clone(&bing),
                Arc::clone(&mymemory),
            ],
            Arc::new(MockDictionary::missing()),
        );

        // 第一次：显式 bing → bing 失败进入冷却 → google 成功。
        let first = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", Some("bing")))
            .await
            .expect("首次应降级到 google 成功");
        assert_eq!(first.provider, "google");
        assert_eq!(google.calls(), 1);
        assert_eq!(bing.calls(), 1);

        // 第二次 auto：google 失败 → bing 冷却跳过 → mymemory 失败。
        let err = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", None))
            .await
            .expect_err("混合跳过 + 失败应报错");
        let message = err.to_string();
        assert!(message.contains("所有翻译源都未能返回结果"), "{message}");
        assert!(
            message.contains("已尝试：Google、MyMemory"),
            "应列出实际尝试的源：{message}"
        );
        assert!(
            message.contains("冷却跳过：Bing"),
            "应列出冷却跳过的源：{message}"
        );
        assert!(message.contains("请检查网络连接后重试"), "{message}");
        assert_eq!(google.calls(), 2);
        assert_eq!(bing.calls(), 1, "冷却中的 bing 不应被调用");
        assert_eq!(mymemory.calls(), 1);
    }

    // ------------------------------ 查词分流 ------------------------------

    #[tokio::test]
    async fn dictionary_and_translation_merge_fields() {
        let google = Arc::new(MockProvider::ok("google"));
        let dictionary = Arc::new(MockDictionary::ok(sample_entry()));
        let translator = build_translator(&[Arc::clone(&google)], Arc::clone(&dictionary));

        let result = translator
            .translate(make_input("hello", "zh-CN", None))
            .await
            .expect("查词 + 翻译应成功");
        assert_eq!(result.original, "hello");
        assert_eq!(result.translated, "[google] hello->zh-CN");
        assert_eq!(result.provider, "google");
        assert_eq!(result.detected_lang, "en");
        assert_eq!(result.target_lang, "zh-CN");
        assert_eq!(result.phonetic.as_deref(), Some("/həˈloʊ/"));
        assert_eq!(
            result.audio_url.as_deref(),
            Some("https://example.com/hello.mp3")
        );
        assert_eq!(
            result.definitions,
            Some(vec![Definition {
                part_of_speech: "noun".to_string(),
                meaning: "A greeting.".to_string(),
                example: Some("Hello there!".to_string()),
            }])
        );
        assert_eq!(result.examples, Some(vec!["Hello there!".to_string()]));
        assert_eq!(result.notice, None);
        assert!(!result.cached);
        assert!(result.word_mode, "查词命中且翻译成功应标记 word_mode=true");
        assert_eq!(dictionary.calls(), 1);
        assert_eq!(google.calls(), 1);
    }

    #[tokio::test]
    async fn dictionary_only_fallback_when_translation_fails() {
        let google = Arc::new(MockProvider::fail("google"));
        let bing = Arc::new(MockProvider::fail("bing"));
        let dictionary = Arc::new(MockDictionary::ok(sample_entry()));
        let translator = build_translator(
            &[Arc::clone(&google), Arc::clone(&bing)],
            Arc::clone(&dictionary),
        );

        let result = translator
            .translate(make_input("hello", "zh-CN", None))
            .await
            .expect("翻译全失败但词典成功时仍应返回 Ok");
        assert_eq!(result.provider, "dictionary");
        assert_eq!(result.translated, "");
        assert_eq!(result.detected_lang, "en");
        assert_eq!(result.original, "hello");
        assert_eq!(result.target_lang, "zh-CN");
        assert_eq!(result.phonetic.as_deref(), Some("/həˈloʊ/"));
        assert_eq!(
            result.audio_url.as_deref(),
            Some("https://example.com/hello.mp3")
        );
        assert!(result.definitions.is_some());
        assert_eq!(result.examples, Some(vec!["Hello there!".to_string()]));
        assert_eq!(
            result.notice.as_deref(),
            Some("翻译源暂不可用，仅显示词典释义")
        );
        assert!(!result.cached);
        assert!(result.word_mode, "词典兜底结果应标记 word_mode=true");
        assert_eq!(dictionary.calls(), 1);
        assert_eq!(google.calls(), 1);
        assert_eq!(bing.calls(), 1);
    }

    #[tokio::test]
    async fn dictionary_not_triggered_for_long_text() {
        let google = Arc::new(MockProvider::ok("google"));
        let dictionary = Arc::new(MockDictionary::ok(sample_entry()));
        let translator = build_translator(&[Arc::clone(&google)], Arc::clone(&dictionary));

        let result = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", None))
            .await
            .expect("长句翻译应成功");
        assert_eq!(dictionary.calls(), 0, "长句不应触发英文词典查询");
        assert!(result.phonetic.is_none());
        assert!(result.audio_url.is_none());
        assert!(result.definitions.is_none());
        assert!(result.examples.is_none());
        assert_eq!(result.provider, "google");
        assert!(!result.word_mode, "长句不应标记 word_mode");
    }

    #[tokio::test]
    async fn dictionary_missing_still_returns_translation() {
        let google = Arc::new(MockProvider::ok("google"));
        let dictionary = Arc::new(MockDictionary::missing());
        let translator = build_translator(&[Arc::clone(&google)], Arc::clone(&dictionary));

        let result = translator
            .translate(make_input("hello", "zh-CN", None))
            .await
            .expect("词典无数据时仍应返回翻译结果");
        assert_eq!(result.provider, "google");
        assert_eq!(result.translated, "[google] hello->zh-CN");
        assert!(result.phonetic.is_none());
        assert!(result.definitions.is_none());
        assert_eq!(result.notice, None);
        assert!(result.word_mode, "查词分流命中但词典无数据时仍属于单词模式");
        assert_eq!(dictionary.calls(), 1);
        assert_eq!(google.calls(), 1);
    }

    #[tokio::test]
    async fn dictionary_and_translation_both_failing_returns_translation_error() {
        let google = Arc::new(MockProvider::fail("google"));
        let dictionary = Arc::new(MockDictionary::missing());
        let translator = build_translator(&[Arc::clone(&google)], Arc::clone(&dictionary));

        let err = translator
            .translate(make_input("hello", "zh-CN", None))
            .await
            .expect_err("两者都失败应返回翻译错误");
        assert_eq!(err.kind(), "translate");
        assert!(err.to_string().contains("所有翻译源都未能返回结果"));
        assert_eq!(dictionary.calls(), 1);
    }

    #[tokio::test]
    async fn empty_original_is_rejected_before_any_provider_call() {
        let google = Arc::new(MockProvider::ok("google"));
        let dictionary = Arc::new(MockDictionary::ok(sample_entry()));
        let translator = build_translator(&[Arc::clone(&google)], Arc::clone(&dictionary));

        let err = translator
            .translate(make_input("   ", "zh-CN", None))
            .await
            .expect_err("空文本应报参数错误");
        assert_eq!(err.kind(), "invalid_input");
        assert!(err.to_string().contains("没有可翻译的文本"));
        assert_eq!(google.calls(), 0);
        assert_eq!(dictionary.calls(), 0);
    }

    // ------------------------------ 结果序列化 ------------------------------

    #[test]
    fn translate_result_serializes_camel_case_and_omits_none_fields() {
        let minimal = TranslateResult {
            original: "hello".to_string(),
            detected_lang: "en".to_string(),
            target_lang: "zh-CN".to_string(),
            translated: "你好".to_string(),
            provider: "google".to_string(),
            cached: false,
            word_mode: false,
            phonetic: None,
            audio_url: None,
            definitions: None,
            examples: None,
            notice: None,
        };
        let value = serde_json::to_value(&minimal).expect("TranslateResult 应可序列化");
        assert_eq!(value["original"], "hello");
        assert_eq!(value["detectedLang"], "en");
        assert_eq!(value["targetLang"], "zh-CN");
        assert_eq!(value["translated"], "你好");
        assert_eq!(value["provider"], "google");
        assert_eq!(value["cached"], false);
        assert_eq!(value["wordMode"], false, "wordMode 应始终输出");
        for omitted in ["phonetic", "audioUrl", "definitions", "examples", "notice"] {
            assert!(
                value.get(omitted).is_none(),
                "None 字段 {omitted} 不应被序列化"
            );
        }

        let full = TranslateResult {
            phonetic: Some("/həˈloʊ/".to_string()),
            audio_url: Some("https://example.com/hello.mp3".to_string()),
            definitions: Some(vec![Definition {
                part_of_speech: "noun".to_string(),
                meaning: "A greeting.".to_string(),
                example: Some("Hello!".to_string()),
            }]),
            examples: Some(vec!["Hello!".to_string()]),
            notice: Some("已切换".to_string()),
            ..minimal.clone()
        };
        let value = serde_json::to_value(&full).expect("完整结果应可序列化");
        assert_eq!(value["audioUrl"], "https://example.com/hello.mp3");
        assert_eq!(value["definitions"][0]["partOfSpeech"], "noun");
        assert_eq!(value["definitions"][0]["meaning"], "A greeting.");
        assert_eq!(value["definitions"][0]["example"], "Hello!");
        assert_eq!(value["examples"][0], "Hello!");
        assert_eq!(value["notice"], "已切换");

        // 往返序列化—反序列化保持一致。
        let json = serde_json::to_string(&full).expect("完整结果应可序列化");
        let back: TranslateResult = serde_json::from_str(&json).expect("应可反序列化");
        assert_eq!(back, full);
    }

    #[test]
    fn definition_serializes_camel_case() {
        let definition = Definition {
            part_of_speech: "verb".to_string(),
            meaning: "To greet.".to_string(),
            example: None,
        };
        let value = serde_json::to_value(&definition).expect("Definition 应可序列化");
        assert_eq!(value["partOfSpeech"], "verb");
        assert_eq!(value["meaning"], "To greet.");
        assert!(value.get("example").is_none());
        let json = serde_json::to_string(&definition).expect("应可序列化");
        let back: Definition = serde_json::from_str(&json).expect("应可反序列化");
        assert_eq!(back, definition);
    }

    // ------------------------------ 缓存感知入口 ------------------------------

    #[tokio::test]
    async fn cache_round_trip_hits_local_cache_without_provider_call() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let google = Arc::new(MockProvider::ok("google"));
        let dictionary = Arc::new(MockDictionary::missing());
        let translator = build_translator(&[Arc::clone(&google)], Arc::clone(&dictionary));

        let first = translate_with_cache(&db, &translator, "hello world", "zh-CN", None, None)
            .await
            .expect("首次翻译应成功");
        assert!(!first.cached, "首次请求应为 cached=false");
        assert_eq!(first.provider, "google");
        assert_eq!(first.original, "hello world");
        assert_eq!(first.target_lang, "zh-CN");
        assert_eq!(first.translated, "[google] hello world->zh-CN");
        assert_eq!(first.detected_lang, "en");
        assert_eq!(google.calls(), 1);
        assert_eq!(dictionary.calls(), 1);

        // 缓存行存在，且各列含义正确。
        let key = cache_key(&normalize_text("hello world"), "zh-CN", "auto");
        let row = db
            .get_translation_cache(&key)
            .expect("读取缓存失败")
            .expect("应写入对应 cache_key 的缓存行");
        assert_eq!(row.cache_key, key);
        assert_eq!(row.source_text, "hello world");
        assert_eq!(row.source_lang, "en");
        assert_eq!(row.target_lang, "zh-CN");
        assert_eq!(
            row.provider, "auto",
            "provider 列应写请求桶而不是实际翻译源"
        );
        let stored: TranslateResult =
            serde_json::from_str(&row.result_json).expect("缓存 JSON 应可解析");
        assert!(!stored.cached, "缓存里保存的 cached 必须为 false");

        // 第二次相同文本/目标语言/首选桶：命中缓存，零网络请求。
        let second = translate_with_cache(&db, &translator, "hello world", "zh-CN", None, None)
            .await
            .expect("第二次应命中缓存");
        assert!(second.cached, "第二次请求应为 cached=true");
        assert_eq!(second.translated, first.translated);
        assert_eq!(second.provider, first.provider);
        assert_eq!(second.detected_lang, first.detected_lang);
        assert_eq!(second.original, "hello world");
        assert_eq!(google.calls(), 1, "命中缓存后不应再调用翻译源");
        assert_eq!(dictionary.calls(), 1, "命中缓存后不应再调用词典");
    }

    #[tokio::test]
    async fn cache_key_uses_provider_bucket_so_new_preferred_refetches() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let google = Arc::new(MockProvider::ok("google"));
        let translator =
            build_translator(&[Arc::clone(&google)], Arc::new(MockDictionary::missing()));

        // 首选桶 google。
        let first = translate_with_cache(
            &db,
            &translator,
            "hello world",
            "zh-CN",
            Some("google"),
            None,
        )
        .await
        .expect("首次翻译应成功");
        assert!(!first.cached);
        assert_eq!(google.calls(), 1);

        // 同一桶（大小写/空白不同也算同一桶）→ 命中缓存。
        let same = translate_with_cache(
            &db,
            &translator,
            "hello world",
            "zh-CN",
            Some(" Google "),
            None,
        )
        .await
        .expect("同桶应命中缓存");
        assert!(same.cached);
        assert_eq!(google.calls(), 1);

        // 换 preferred（桶不同）→ 重新调用 provider。
        let other =
            translate_with_cache(&db, &translator, "hello world", "zh-CN", Some("bing"), None)
                .await
                .expect("换桶应重新请求");
        assert!(!other.cached);
        assert_eq!(google.calls(), 2);
        assert_eq!(
            other.provider, "google",
            "bing 桶链路为 bing→google，实际命中 google"
        );
        assert_eq!(other.original, "hello world");

        // bing 桶的缓存行 provider 列写的是请求桶 bing；google 桶缓存行仍保留。
        let bing_key = cache_key(&normalize_text("hello world"), "zh-CN", "bing");
        let bing_row = db
            .get_translation_cache(&bing_key)
            .expect("读取缓存失败")
            .expect("应写入 bing 桶缓存行");
        assert_eq!(bing_row.provider, "bing");
        let google_key = cache_key(&normalize_text("hello world"), "zh-CN", "google");
        assert!(
            db.get_translation_cache(&google_key)
                .expect("读取缓存失败")
                .is_some(),
            "google 桶缓存行应仍然存在"
        );
    }

    #[tokio::test]
    async fn cache_normalizes_whitespace_but_preserves_original() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let google = Arc::new(MockProvider::ok("google"));
        let translator =
            build_translator(&[Arc::clone(&google)], Arc::new(MockDictionary::missing()));

        let first = translate_with_cache(&db, &translator, "  hello   world ", "zh-CN", None, None)
            .await
            .expect("首次翻译应成功");
        assert!(!first.cached);
        assert_eq!(
            first.original, "hello   world",
            "original 只 trim，不折叠内部空白"
        );
        assert_eq!(google.calls(), 1);

        // 多余空白归一化后命中同一缓存键。
        let second = translate_with_cache(&db, &translator, "hello world", "zh-CN", None, None)
            .await
            .expect("归一化后应命中缓存");
        assert!(second.cached, "空白归一化后应命中同一缓存");
        assert_eq!(google.calls(), 1, "命中缓存后不应再调用翻译源");
        assert_eq!(
            second.original, "hello world",
            "命中缓存时 original 取本次请求 trim 后的文本"
        );
        assert_eq!(second.translated, first.translated);
    }

    #[tokio::test]
    async fn empty_and_overlong_text_are_rejected_before_network() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let google = Arc::new(MockProvider::ok("google"));
        let dictionary = Arc::new(MockDictionary::ok(sample_entry()));
        let translator = build_translator(&[Arc::clone(&google)], Arc::clone(&dictionary));

        let err = translate_with_cache(&db, &translator, "   ", "zh-CN", None, None)
            .await
            .expect_err("空文本应报错");
        assert_eq!(err.kind(), "invalid_input");
        assert!(err.to_string().contains("没有可翻译的文本"));

        let overlong = "长".repeat(MAX_TRANSLATE_CHARS + 1);
        let err = translate_with_cache(&db, &translator, &overlong, "zh-CN", None, None)
            .await
            .expect_err("超长文本应报错");
        assert_eq!(err.kind(), "invalid_input");
        assert!(err.to_string().contains("选区过长，请分段翻译"));
        assert_eq!(google.calls(), 0, "校验失败不应触发翻译源");
        assert_eq!(dictionary.calls(), 0, "校验失败不应触发词典");

        // 恰好 4000 字允许翻译（不触发词典，因为远超单词长度限制）。
        let boundary = "a".repeat(MAX_TRANSLATE_CHARS);
        let ok = translate_with_cache(&db, &translator, &boundary, "zh-CN", None, None)
            .await
            .expect("4000 字边界应允许翻译");
        assert!(!ok.cached);
        assert_eq!(google.calls(), 1);
    }

    #[tokio::test]
    async fn corrupt_cache_row_is_ignored_and_overwritten() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let google = Arc::new(MockProvider::ok("google"));
        let translator =
            build_translator(&[Arc::clone(&google)], Arc::new(MockDictionary::missing()));

        let key = cache_key(&normalize_text("hello world"), "zh-CN", "auto");
        db.put_translation_cache(&TranslationCacheEntry {
            cache_key: key.clone(),
            source_text: "hello world".to_string(),
            source_lang: "en".to_string(),
            target_lang: "zh-CN".to_string(),
            provider: "auto".to_string(),
            result_json: "not-json".to_string(),
            created_at: 1,
        })
        .expect("写入损坏缓存失败");

        let result = translate_with_cache(&db, &translator, "hello world", "zh-CN", None, None)
            .await
            .expect("缓存损坏时应回退到重新翻译");
        assert!(!result.cached);
        assert_eq!(google.calls(), 1);
        let row = db
            .get_translation_cache(&key)
            .expect("读取缓存失败")
            .expect("缓存行应仍存在");
        assert!(
            serde_json::from_str::<TranslateResult>(&row.result_json).is_ok(),
            "损坏的缓存应被覆盖为合法 JSON"
        );
    }

    #[tokio::test]
    async fn failed_translation_is_not_cached() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let google = Arc::new(MockProvider::fail("google"));
        let translator =
            build_translator(&[Arc::clone(&google)], Arc::new(MockDictionary::missing()));

        let err = translate_with_cache(&db, &translator, LONG_SENTENCE, "zh-CN", None, None)
            .await
            .expect_err("全部失败应返回错误");
        assert_eq!(err.kind(), "translate");
        assert_eq!(google.calls(), 1);
        let key = cache_key(&normalize_text(LONG_SENTENCE), "zh-CN", "auto");
        assert!(
            db.get_translation_cache(&key)
                .expect("读取缓存失败")
                .is_none(),
            "失败结果不应写入缓存"
        );
    }

    #[tokio::test]
    async fn dictionary_fallback_result_is_not_cached_and_retried() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let google = Arc::new(MockProvider::fail("google"));
        let dictionary = Arc::new(MockDictionary::ok(sample_entry()));
        let translator = build_translator(&[Arc::clone(&google)], Arc::clone(&dictionary));

        let first = translate_with_cache(&db, &translator, "hello", "zh-CN", None, None)
            .await
            .expect("词典成功 + 翻译链全失败应返回词典兜底结果");
        assert_eq!(first.provider, "dictionary");
        assert_eq!(first.translated, "");
        assert!(first.word_mode);
        assert!(!first.cached);
        assert_eq!(google.calls(), 1);

        let key = cache_key(&normalize_text("hello"), "zh-CN", "auto");
        assert!(
            db.get_translation_cache(&key)
                .expect("读取缓存失败")
                .is_none(),
            "词典兜底结果（无译文）不应写入缓存"
        );

        // 再次调用不会命中缓存直接返回空译文，仍会尝试翻译源（并再次走词典兜底）。
        let second = translate_with_cache(&db, &translator, "hello", "zh-CN", None, None)
            .await
            .expect("第二次仍应返回词典兜底结果");
        assert_eq!(second.provider, "dictionary");
        assert_eq!(second.translated, "");
        assert_eq!(google.calls(), 2, "词典兜底未缓存，第二次应再次尝试翻译源");
        assert_eq!(dictionary.calls(), 2, "第二次仍应查询词典");
    }

    #[tokio::test]
    async fn cached_result_drops_notice_and_keeps_current_request_fields() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        // google 首次失败、之后成功；bing 成功 → 首次 auto 请求降级到 bing 并带降级提示。
        let google = Arc::new(MockProvider::fail_then_ok("google"));
        let bing = Arc::new(MockProvider::ok("bing"));
        let translator = build_translator(
            &[Arc::clone(&google), Arc::clone(&bing)],
            Arc::new(MockDictionary::missing()),
        );

        let first = translate_with_cache(&db, &translator, LONG_SENTENCE, "zh-CN", None, None)
            .await
            .expect("首次应降级成功");
        assert_eq!(first.provider, "bing");
        assert_eq!(
            first.notice.as_deref(),
            Some("Google 暂不可用，已切换至 Bing")
        );
        assert!(!first.cached);
        assert!(!first.word_mode);
        assert_eq!(google.calls(), 1);
        assert_eq!(bing.calls(), 1);

        // 缓存 JSON 中不保留降级提示，cached 固定为 false，wordMode 正常输出。
        let key = cache_key(&normalize_text(LONG_SENTENCE), "zh-CN", "auto");
        let row = db
            .get_translation_cache(&key)
            .expect("读取缓存失败")
            .expect("应写入缓存行");
        assert!(
            !row.result_json.contains("notice"),
            "缓存 JSON 不应保留降级提示：{}",
            row.result_json
        );
        let stored: TranslateResult =
            serde_json::from_str(&row.result_json).expect("缓存 JSON 应可解析");
        assert!(stored.notice.is_none());
        assert!(!stored.cached);
        assert!(!stored.word_mode);
        let stored_value = serde_json::to_value(&stored).expect("应可序列化");
        assert_eq!(stored_value["wordMode"], false);

        // 命中缓存：cached=true、notice=None，original/targetLang 取本次请求值。
        let spaced = "  The quick  brown fox jumps over the lazy dog.  ";
        let second = translate_with_cache(&db, &translator, spaced, "zh-CN", None, None)
            .await
            .expect("归一化后应命中缓存");
        assert!(second.cached, "第二次请求应命中缓存");
        assert!(second.notice.is_none(), "命中缓存不应复用旧降级提示");
        assert_eq!(
            second.original, "The quick  brown fox jumps over the lazy dog.",
            "original 取本次请求 trim 后的文本（不折叠内部空白）"
        );
        assert_eq!(second.target_lang, "zh-CN");
        assert_eq!(second.provider, "bing");
        assert!(!second.word_mode);
        assert_eq!(google.calls(), 1, "命中缓存后不应再调用翻译源");
        assert_eq!(bing.calls(), 1, "命中缓存后不应再调用翻译源");
    }

    #[tokio::test]
    async fn word_mode_result_serializes_true_for_dictionary_branch() {
        let google = Arc::new(MockProvider::ok("google"));
        let dictionary = Arc::new(MockDictionary::ok(sample_entry()));
        let translator = build_translator(&[Arc::clone(&google)], Arc::clone(&dictionary));

        let result = translator
            .translate(make_input("Hello!", "zh-CN", None))
            .await
            .expect("带标点的英文单词应命中查词模式");
        assert!(result.word_mode);
        let value = serde_json::to_value(&result).expect("应可序列化");
        assert_eq!(value["wordMode"], true, "单词模式结果应输出 wordMode=true");

        // 句子模式：wordMode=false。
        let sentence = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", None))
            .await
            .expect("长句翻译应成功");
        assert!(!sentence.word_mode);
        let value = serde_json::to_value(&sentence).expect("应可序列化");
        assert_eq!(
            value["wordMode"], false,
            "句子模式结果应输出 wordMode=false"
        );
    }

    #[test]
    fn legacy_cache_json_without_word_mode_defaults_to_false() {
        // 旧版缓存 JSON 没有 wordMode 字段（也没有 notice），应能反序列化且回退 false。
        let legacy = r#"{"original":"hello world","detectedLang":"en","targetLang":"zh-CN","translated":"你好世界","provider":"google","cached":false}"#;
        let parsed: TranslateResult = serde_json::from_str(legacy).expect("旧版缓存 JSON 应可解析");
        assert!(!parsed.word_mode, "缺少 wordMode 字段时应回退 false");
        assert!(parsed.notice.is_none());
        assert_eq!(parsed.translated, "你好世界");
    }

    #[tokio::test]
    async fn fallback_bucket_puts_injected_libre_first() {
        // 注入 mymemory + libre mock：fallback 桶应把 libre 排到最前并先调用它。
        let mymemory = Arc::new(MockProvider::ok("mymemory"));
        let libre = Arc::new(MockProvider::ok("libre"));
        let translator = build_translator(
            &[Arc::clone(&mymemory), Arc::clone(&libre)],
            Arc::new(MockDictionary::missing()),
        );
        let ids: Vec<&'static str> = translator
            .build_chain("fallback", None)
            .iter()
            .map(|provider| provider.id())
            .collect();
        assert_eq!(
            ids,
            vec!["libre", "mymemory"],
            "存在 libre 时 fallback 应优先 libre"
        );

        let result = translator
            .translate(make_input(LONG_SENTENCE, "zh-CN", Some("fallback")))
            .await
            .expect("fallback 应成功");
        assert_eq!(result.provider, "libre", "libre 应被先调用");
        assert_eq!(libre.calls(), 1);
        assert_eq!(mymemory.calls(), 0, "libre 成功时不应再调用 mymemory");

        // 没有 libre 时 fallback 仍保持 mymemory 第一。
        let google = Arc::new(MockProvider::ok("google"));
        let mymemory_only = Arc::new(MockProvider::ok("mymemory"));
        let without_libre = build_translator(
            &[Arc::clone(&google), Arc::clone(&mymemory_only)],
            Arc::new(MockDictionary::missing()),
        );
        let ids: Vec<&'static str> = without_libre
            .build_chain("fallback", None)
            .iter()
            .map(|provider| provider.id())
            .collect();
        assert_eq!(
            ids,
            vec!["mymemory", "google"],
            "无 libre 时 fallback 仍优先 mymemory"
        );
    }
}
