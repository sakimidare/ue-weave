//! 单独校验可见文字内容及顺序。
use crate::diagnostic::{Details, Diagnostic, WarningKind};
use scraper::{ElementRef, Html, Node};
use std::collections::HashSet;

/// 一次性收集“自身位于某类祖先之下”的节点，避免逐节点回溯祖先。
#[derive(Default)]
struct Exclusions {
    /// 祖先属于脚本、嵌入内容、SVG、书签或 PDF 占位。
    skipped: HashSet<ego_tree::NodeId>,
    /// 自身或祖先属于预格式化内容。
    literal: HashSet<ego_tree::NodeId>,
    /// 祖先属于可用的 PDF 占位元素。
    pdf: HashSet<ego_tree::NodeId>,
    /// 祖先属于带 pdfsrc 的 PDF 占位元素，不论地址是否可用。
    placeholder: HashSet<ego_tree::NodeId>,
}

fn exclusions(root: ElementRef) -> Exclusions {
    let mut result = Exclusions::default();
    for element in root.descendants().filter_map(ElementRef::wrap) {
        let name = element.value().name();
        let skipped = matches!(
            name,
            "script" | "style" | "iframe" | "object" | "embed" | "svg" | "math"
        ) || crate::media::bookmark(element);
        let literal = name == "pre" || crate::model::InlineKind::from_tag(name).is_some();
        let pdf = crate::attachment::embedded_pdf(element).is_some();
        let placeholder = element
            .value()
            .classes()
            .any(|class| class == "wp_pdf_player")
            && element.value().attr("pdfsrc").is_some();
        if !(skipped || literal || pdf || placeholder) {
            continue;
        }
        for node in element.descendants().skip(1) {
            if skipped {
                result.skipped.insert(node.id());
            }
            if literal {
                result.literal.insert(node.id());
            }
            if pdf {
                result.pdf.insert(node.id());
            }
            if placeholder {
                result.placeholder.insert(node.id());
            }
        }
    }
    result
}

fn visible_text(root: ElementRef, excluded: &Exclusions) -> String {
    let mut text = String::new();
    for node in root.descendants() {
        if excluded.skipped.contains(&node.id()) {
            continue;
        }
        if let Some(element) = ElementRef::wrap(node) {
            if crate::media::bookmark(element) {
                continue;
            }
            if matches!(element.value().name(), "svg" | "math") {
                text.push_str(&crate::media::alternative(element));
            } else if crate::media::special(element.value().name()) {
                for (_, label) in crate::media::links(element) {
                    text.push_str(&label);
                }
            }
            if let Some((_, title)) = crate::attachment::embedded_pdf(element) {
                text.push_str(&title);
            }
            if let Some(title) = crate::attachment::empty_link_label(element) {
                text.push_str(&title);
            }
        }
        if let Node::Text(value) = node.value() {
            if !excluded.pdf.contains(&node.id()) {
                if excluded.literal.contains(&node.id()) {
                    text.push_str(value);
                } else {
                    text.push_str(&crate::rules::clean_sentinel(value));
                }
            }
        }
    }
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}

pub fn check(root: ElementRef, ir: &mut crate::model::Ir) {
    let root_excluded = exclusions(root);
    let original = visible_text(root, &root_excluded);
    let output = Html::parse_fragment(&crate::renderer::render(ir));
    let output_root = output.root_element();
    let output_excluded = exclusions(output_root);
    let reconstructed = visible_text(output_root, &output_excluded);
    let matches = original == reconstructed;
    let evidence = serde_json::json!({
        "value": if matches {"matched"} else {"mismatch"},
        "confidence": "high",
        "reason": "对比正文文字、PDF 及无文字附件链接的原有标题与重建 HTML 的非空白文字顺序；空白和结构另行记录",
        "source_nodes": ["n0"],
        "original_characters": original.chars().count(),
        "reconstructed_characters": reconstructed.chars().count(),
    });
    ir.metadata
        .insert("content_integrity".into(), evidence.clone());
    if !matches {
        let offset = original
            .chars()
            .zip(reconstructed.chars())
            .take_while(|(a, b)| a == b)
            .count();
        ir.warnings.push(Diagnostic::new(
            WarningKind::ContentIntegrityMismatch,
            Details {
                value: serde_json::json!(evidence),
                confidence: Some("high".to_owned()),
                reason: Some("正文文字或顺序存在差异".to_owned()),
                source_nodes: vec![("n0").to_string()],
                first_difference: Some(offset),
                original_excerpt: Some(
                    (original
                        .chars()
                        .skip(offset.saturating_sub(20))
                        .take(80)
                        .collect::<String>())
                    .to_owned(),
                ),
                reconstructed_excerpt: Some(
                    (reconstructed
                        .chars()
                        .skip(offset.saturating_sub(20))
                        .take(80)
                        .collect::<String>())
                    .to_owned(),
                ),
                ..Default::default()
            },
        ));
    }
    let base = ir
        .metadata
        .get("resolved_base_url")
        .and_then(serde_json::Value::as_str)
        .and_then(|value| url::Url::parse(value).ok());
    let expected = resources(root, &root_excluded, &base);
    let actual = resources(output_root, &output_excluded, &base);
    let resources_match = expected == actual;
    ir.metadata.insert(
        "resource_integrity".into(),
        serde_json::json!({
            "value": if resources_match {"matched"} else {"mismatch"},
            "expected": expected,
            "actual": actual,
            "reason": "独立统计正文图片、超链接和 PDF 阅读器地址，比较 URL 与出现次数",
        }),
    );
    if !resources_match {
        ir.warnings.push(Diagnostic::new(
            WarningKind::ResourceIntegrityMismatch,
            Details {
                source_nodes: vec![("n0").to_string()],
                expected: serde_json::json!(expected),
                actual: serde_json::json!(actual),
                reason: Some("资源地址或数量发生变化，详见 expected 与 actual".to_owned()),
                ..Default::default()
            },
        ));
    }
}

fn resources(
    root: ElementRef,
    excluded: &Exclusions,
    base: &Option<url::Url>,
) -> std::collections::BTreeMap<String, usize> {
    let mut result = std::collections::BTreeMap::new();
    for node in root.descendants().filter_map(ElementRef::wrap) {
        if excluded.skipped.contains(&node.id()) || excluded.placeholder.contains(&node.id()) {
            continue;
        }
        let pdf = node.value().classes().any(|class| class == "wp_pdf_player");
        if crate::media::bookmark(node) {
            continue;
        }
        if crate::media::special(node.value().name())
            && !matches!(node.value().name(), "svg" | "math")
        {
            for (url, _) in crate::media::links(node) {
                let url = crate::rules::absolute_url(base.as_ref(), &url);
                *result.entry(format!("link:{url}")).or_insert(0) += 1;
            }
        }
        let resource = if pdf {
            node.value().attr("pdfsrc").map(|url| ("link", url))
        } else {
            match node.value().name() {
                "img" | "v:imagedata" if !crate::rules::attachment_icon(node) => {
                    node.value().attr("src").map(|url| ("image", url))
                }
                "a" => node.value().attr("href").map(|url| ("link", url)),
                _ => None,
            }
        };
        if let Some((kind, url)) = resource {
            if crate::safety::safe_url(url, kind == "image") {
                let url = crate::rules::absolute_url(base.as_ref(), url);
                *result.entry(format!("{kind}:{url}")).or_insert(0) += 1;
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use scraper::Html;
    #[test]
    fn detects_image_loss_even_when_visible_text_matches() {
        let doc =
            Html::parse_document("<div class='Article_Content'><p>正文<img src='a.png'></p></div>");
        let root = doc
            .select(&scraper::Selector::parse(".Article_Content").unwrap())
            .next()
            .unwrap();
        let mut ir = crate::parser::parse(&doc, ".Article_Content", false, None).unwrap();
        assert_eq!(ir.metadata["resource_integrity"]["value"], "matched");
        ir.blocks[0].runs.retain(|run| run.image.is_none());
        super::check(root, &mut ir);
        assert_eq!(ir.metadata["content_integrity"]["value"], "matched");
        assert_eq!(ir.metadata["resource_integrity"]["value"], "mismatch");
    }
    #[test]
    fn detects_loss_duplication_and_order_changes() {
        let document = Html::parse_document(
            "<div class='Article_Content'><p>甲乙丙</p><script>跳过</script></div>",
        );
        let root = document
            .select(&scraper::Selector::parse(".Article_Content").unwrap())
            .next()
            .unwrap();
        for edited in ["甲丙", "甲乙乙丙", "丙乙甲"] {
            let mut ir = crate::parser::parse(&document, ".Article_Content", false, None).unwrap();
            assert_eq!(ir.metadata["content_integrity"]["value"], "matched");
            ir.blocks[0].runs[0].text = edited.into();
            super::check(root, &mut ir);
            assert_eq!(ir.metadata["content_integrity"]["value"], "mismatch");
            assert!(ir
                .warnings
                .iter()
                .any(|warning| warning["kind"] == "content-integrity-mismatch"));
        }
    }
}
