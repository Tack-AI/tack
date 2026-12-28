#![allow(clippy::unwrap_used)]

use tack_app::tui::dialogs::{ModelDialog, ModelEntry};
use tack_app::tui::theme::Theme;
use tack_tui::{InputEvent, Key, KeyEvent, Modifiers};

fn entry(provider: &str, id: &str, rank: Option<i32>, label: Option<&str>) -> ModelEntry {
    ModelEntry {
        provider: provider.to_string(),
        id: id.to_string(),
        name: id.to_string(),
        rank,
        label: label.map(str::to_string),
    }
}

fn dialog(entries: Vec<ModelEntry>, current: &str, default: Option<&str>) -> ModelDialog {
    ModelDialog::new(
        entries,
        Vec::new(),
        current.to_string(),
        default.map(str::to_string),
        Theme::dark(),
    )
}

fn type_query(dialog: &mut ModelDialog, query: &str) {
    for character in query.chars() {
        assert!(dialog.handle_input(&InputEvent::Key(KeyEvent {
            key: Key::Char(character),
            modifiers: Modifiers::NONE,
            is_release: false,
        })));
    }
}

fn rows(dialog: &mut ModelDialog) -> Vec<String> {
    dialog
        .render(240)
        .into_iter()
        .map(|line| line.text())
        .filter(|line| (line.starts_with("→ ") || line.starts_with("  ")) && line.contains(" ["))
        .collect()
}

fn row_id(row: &str) -> &str {
    row.trim_start_matches(['→', ' ', '✓'])
        .split(' ')
        .next()
        .unwrap()
}

#[test]
fn empty_query_sorts_current_default_provider_rank_and_id() {
    let mut selector = dialog(
        vec![
            entry("other", "a", None, None),
            entry("acme", "draft", Some(2), None),
            entry("acme", "z", None, None),
            entry("acme", "current", Some(3), None),
            entry("acme", "default", Some(2), None),
            entry("acme", "a", None, None),
        ],
        "acme/current",
        Some("acme/default"),
    );

    let ids = rows(&mut selector)
        .iter()
        .map(|row| row_id(row).to_string())
        .collect::<Vec<_>>();
    assert_eq!(ids, ["current", "default", "a", "z", "draft", "a"]);
    assert!(rows(&mut selector)[0].ends_with('✓'));
    assert!(rows(&mut selector)[1].contains("default"));
}

#[test]
fn label_is_rendered_and_searchable() {
    let mut selector = dialog(
        vec![
            entry("acme", "primary", None, Some("preset")),
            entry(
                "acme",
                "helper",
                Some(3),
                Some("hf cache · speculative draft"),
            ),
        ],
        "",
        None,
    );
    type_query(&mut selector, "speculative");

    let rendered = rows(&mut selector);
    assert_eq!(rendered.len(), 1, "{rendered:?}");
    assert_eq!(row_id(&rendered[0]), "helper");
    assert!(rendered[0].contains("helper · hf cache · speculative draft [acme]"));
}

#[test]
fn search_penalizes_each_rank_step_without_beating_text_quality() {
    let models = || {
        vec![
            entry(
                "llama.cpp",
                "z-lab/Qwen3.8-27B-DFlash2-GGUF:Q4_K_M",
                Some(3),
                None,
            ),
            entry(
                "llama.cpp",
                "unsloth/Qwen3.8-27B-GGUF:Q4_K_M",
                Some(2),
                None,
            ),
            entry(
                "llama.cpp",
                "bartowski/Llama-3.2-3B-Instruct-GGUF:Q4_K_M",
                Some(1),
                None,
            ),
            entry("llama.cpp", "qwen3.8-27b", None, None),
            entry("llama.cpp", "gemma-3-12b", None, None),
        ]
    };

    let mut selector = dialog(models(), "", None);
    type_query(&mut selector, "27b");
    let ids = rows(&mut selector)
        .iter()
        .map(|row| row_id(row).to_string())
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            "qwen3.8-27b",
            "unsloth/Qwen3.8-27B-GGUF:Q4_K_M",
            "z-lab/Qwen3.8-27B-DFlash2-GGUF:Q4_K_M",
        ]
    );

    let mut selector = dialog(models(), "", None);
    type_query(&mut selector, "3b");
    let rendered = rows(&mut selector);
    assert_eq!(
        row_id(&rendered[0]),
        "bartowski/Llama-3.2-3B-Instruct-GGUF:Q4_K_M"
    );
}

#[test]
fn default_keyword_still_puts_the_default_model_first() {
    let mut selector = dialog(
        vec![
            entry("acme", "defaultish", None, None),
            entry("acme", "chosen", None, None),
        ],
        "",
        Some("acme/chosen"),
    );
    type_query(&mut selector, "def");
    let rendered = rows(&mut selector);
    assert_eq!(row_id(&rendered[0]), "chosen");
}

#[test]
fn sparse_custom_override_applies_label_and_rank_without_losing_catalog_fields() {
    let dir = tempfile::tempdir().unwrap();
    let base = tack_ai::providers::builtin_model("deepseek", "deepseek-v4-pro").unwrap();
    std::fs::write(
        dir.path().join("models.json"),
        r#"{"providers":{"deepseek":{"baseUrl":"https://api.deepseek.com/v1","api":"openai-completions","models":[{"id":"deepseek-v4-pro","rank":2,"label":"secondary"}]}}}"#,
    )
    .unwrap();

    let resolved =
        tack_app::model::resolve_model("deepseek", Some("deepseek-v4-pro"), dir.path()).unwrap();
    assert_eq!(resolved.rank, Some(2));
    assert_eq!(resolved.label.as_deref(), Some("secondary"));
    assert_eq!(resolved.name, base.name);
    assert_eq!(resolved.context_window, base.context_window);
}
