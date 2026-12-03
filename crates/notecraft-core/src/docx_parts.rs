//! The fixed parts of an exported Word document: styles, list numbering and the page number footer.

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

/// One paragraph style: id, name shown by Word, paragraph properties, run properties.
fn style(id: &str, name: &str, ppr: &str, rpr: &str) -> String {
    format!(
        "<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr>{ppr}</w:pPr><w:rPr>{rpr}</w:rPr></w:style>"
    )
}

fn size(points: u32) -> String {
    format!("<w:sz w:val=\"{0}\"/><w:szCs w:val=\"{0}\"/>", points * 2)
}

fn heading(level: u8, points: u32, before: u32) -> String {
    style(
        &format!("Heading{level}"),
        &format!("heading {level}"),
        &format!(
            "<w:keepNext/><w:spacing w:before=\"{before}\" w:after=\"120\"/><w:outlineLvl w:val=\"{}\"/>",
            level - 1
        ),
        &format!("<w:b/><w:color w:val=\"1F2937\"/>{}", size(points)),
    )
}

pub(crate) fn styles() -> String {
    let shade = |fill: &str| format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>");
    let mut o = format!(
        "{HEAD}<w:styles {NS}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:cs=\"Calibri\"/>{}</w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"120\" w:line=\"264\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/><w:rPr><w:color w:val=\"262626\"/></w:rPr></w:style>",
        size(11)
    );
    o.push_str(&style(
        "Title",
        "Title",
        "<w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"8\" w:color=\"D9D9D9\"/></w:pBdr><w:spacing w:after=\"280\"/>",
        &format!("<w:b/><w:color w:val=\"111827\"/>{}", size(24)),
    ));
    o.push_str(&heading(1, 18, 360));
    o.push_str(&heading(2, 14, 280));
    o.push_str(&heading(3, 12, 200));
    o.push_str(&style("ListParagraph", "List Paragraph", "<w:spacing w:after=\"40\"/>", ""));
    o.push_str(&style(
        "Quote",
        "Quote",
        "<w:pBdr><w:left w:val=\"single\" w:sz=\"18\" w:space=\"10\" w:color=\"9CA3AF\"/></w:pBdr><w:ind w:left=\"320\"/>",
        "<w:i/><w:color w:val=\"4B5563\"/>",
    ));
    o.push_str(&style(
        "Callout",
        "Callout",
        &format!("{}<w:ind w:left=\"120\" w:right=\"120\"/>", shade("F3F4F6")),
        "",
    ));
    o.push_str(&style(
        "Code",
        "Code",
        &format!(
            "{}<w:spacing w:line=\"240\" w:lineRule=\"auto\"/><w:ind w:left=\"120\" w:right=\"120\"/>",
            shade("F6F7F8")
        ),
        &format!("<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\"/>{}", size(10)),
    ));
    o.push_str(&style(
        "Caption",
        "caption",
        "<w:jc w:val=\"center\"/><w:spacing w:after=\"200\"/>",
        &format!("<w:i/><w:color w:val=\"6B7280\"/>{}", size(9)),
    ));
    o.push_str(&style(
        "TableText",
        "Table Text",
        "<w:spacing w:before=\"40\" w:after=\"40\" w:line=\"240\" w:lineRule=\"auto\"/>",
        &size(10),
    ));
    o.push_str(&style(
        "Footer",
        "footer",
        "<w:jc w:val=\"right\"/><w:spacing w:after=\"0\"/>",
        &format!("<w:color w:val=\"9CA3AF\"/>{}", size(9)),
    ));
    o.push_str("</w:styles>");
    o
}

/// List 1 is the bullets; list `k + 2` is the `k`-th numbered list, restarting at 1 at its level.
pub(crate) fn numbering(numbered_lists: &[u8]) -> String {
    let levels = |bullet: bool| -> String {
        (0..9)
            .map(|l| {
                let (format, text) = if bullet {
                    ("bullet", ["•", "◦", "▪"][l % 3].to_string())
                } else {
                    (["decimal", "lowerLetter", "lowerRoman"][l % 3], format!("%{}.", l + 1))
                };
                format!(
                    "<w:lvl w:ilvl=\"{l}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{format}\"/><w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>",
                    720 + l * 360
                )
            })
            .collect()
    };
    let mut o = format!(
        "{HEAD}<w:numbering {NS}><w:abstractNum w:abstractNumId=\"0\">{}</w:abstractNum><w:abstractNum w:abstractNumId=\"1\">{}</w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>",
        levels(true),
        levels(false)
    );
    for (k, level) in numbered_lists.iter().enumerate() {
        o.push_str(&format!(
            "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"{level}\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>",
            k + 2
        ));
    }
    o.push_str("</w:numbering>");
    o
}

pub(crate) fn footer() -> String {
    format!(
        "{HEAD}<w:ftr {NS}><w:p><w:pPr><w:pStyle w:val=\"Footer\"/></w:pPr><w:fldSimple w:instr=\" PAGE \"><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p></w:ftr>"
    )
}
