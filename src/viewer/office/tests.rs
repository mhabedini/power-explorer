//! Files as Office and LibreOffice write them, made here by hand, and what is read from them.

use super::*;
use crate::viewer::page::{Look, Named, Shown, Side, Sign, What, Words};
use crate::viewer::reader::{Answer, Facts, How, Reader, Want, Wish};
use crate::viewer::text::Store;
use std::io::{Cursor, Write};

pub fn zipped(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

pub fn png(size: [usize; 2], color: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, size[0] as u32, size[1] as u32);
    encoder.set_color(png::ColorType::Rgb);
    let bytes: Vec<u8> = (0..size[0] * size[1]).flat_map(|n| { let (x, y) = (n % size[0], n / size[0]); if (x / 40 + y / 40) % 2 == 0 { color } else { color.map(|c| c / 2 + 100) } }).collect();
    encoder.write_header().unwrap().write_image_data(&bytes).unwrap();
    out
}

const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn rels(all: &[(&str, &str, &str)]) -> String {
    let one = |(id, kind, to): &(&str, &str, &str)| format!(r#"<Relationship Id="{id}" Type="{RELS}/{kind}" Target="{to}"{}/>"#, if to.contains("://") { r#" TargetMode="External""# } else { "" });
    format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}</Relationships>"#, all.iter().map(one).collect::<String>())
}

const CORE: &str = r#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>The river report</dc:title><dc:creator>سارا R.</dc:creator></cp:coreProperties>"#;

fn wordy(tag: &str, inside: &str) -> String {
    format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:{tag} xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="{RELS}" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{inside}</w:{tag}>"#)
}

const STYLES: &str = r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri"/><w:sz w:val="22"/><w:szCs w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:color w:val="2F5496"/><w:sz w:val="32"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Own"><w:name w:val="My part"/><w:basedOn w:val="Heading1"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:pPr><w:jc w:val="center"/></w:pPr><w:rPr><w:sz w:val="56"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="TOC2"><w:name w:val="toc 2"/><w:basedOn w:val="Normal"/></w:style>
<w:style w:type="character" w:styleId="Strong"><w:name w:val="Strong"/><w:rPr><w:b/><w:bCs/></w:rPr></w:style>
<w:style w:type="table" w:styleId="Grid4"><w:name w:val="Grid Table 4"/></w:style>"#;

const NUMBERING: &str = r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val=""/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="o"/></w:lvl></w:abstractNum>
<w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%1.%2)"/></w:lvl></w:abstractNum>
<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
<w:num w:numId="3"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num>"#;

fn item(list: u32, step: u32, text: &str) -> String {
    format!(r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{step}"/><w:numId w:val="{list}"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#)
}

fn drawing(id: &str) -> String {
    format!(r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:drawing><wp:inline><wp:extent cx="2794000" cy="1397000"/><wp:docPr id="1" name="Picture 1" descr="A river"/><a:graphic><a:graphicData uri="x"><pic:pic><pic:blipFill><a:blip r:embed="{id}"/></pic:blipFill><pic:spPr><a:xfrm><a:ext cx="2794000" cy="1397000"/></a:xfrm></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#)
}

pub fn body() -> String {
    let cell = |about: &str, text: &str| format!("<w:tc><w:tcPr>{about}</w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>");
    let table = format!(
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="Grid4"/><w:tblLook w:val="04A0" w:firstRow="1"/></w:tblPr><w:tr>{}{}{}</w:tr><w:tr>{}{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>"#,
        cell("", "Place"), cell("", "Spring"), cell("", "Autumn"),
        cell(r#"<w:vMerge w:val="restart"/>"#, "North"), cell("", "12"), cell("", "30"),
        cell("<w:vMerge/>", ""), cell(r#"<w:gridSpan w:val="2"/>"#, "nothing was measured"),
    );
    [
        r#"<w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>The river report</w:t></w:r></w:p>"#.to_owned(),
        r#"<w:sdt><w:sdtContent><w:p><w:pPr><w:pStyle w:val="TOC2"/></w:pPr><w:hyperlink w:anchor="_Toc1"><w:r><w:t>Banks</w:t></w:r><w:r><w:tab/><w:t>2</w:t></w:r></w:hyperlink></w:p></w:sdtContent></w:sdt>"#.into(),
        r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:bookmarkStart w:id="0" w:name="_Toc1"/><w:r><w:t>Banks</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>"#.into(),
        concat!(r#"<w:p><w:r><w:t xml:space="preserve">It rose </w:t></w:r><w:r><w:rPr><w:rStyle w:val="Strong"/></w:rPr><w:t>twice</w:t></w:r><w:r><w:t xml:space="preserve"> in </w:t></w:r><w:r><w:rPr><w:i/><w:color w:val="C00000"/></w:rPr><w:t>May</w:t></w:r>"#,
            r#"<w:del><w:r><w:delText>gone</w:delText><w:t>gone</w:t></w:r></w:del><w:ins><w:r><w:t>, and H</w:t></w:r></w:ins><w:r><w:rPr><w:vertAlign w:val="subscript"/></w:rPr><w:t>2</w:t></w:r><w:r><w:t>O with it</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r><w:r><w:t>.</w:t></w:r></w:p>"#).into(),
        r#"<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r><w:hyperlink r:id="rId9"><w:r><w:t>the page</w:t></w:r></w:hyperlink><w:r><w:t xml:space="preserve"> or </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> HYPERLINK "https://example.org/b" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>that one</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>secret</w:t></w:r></w:p>"#.into(),
        item(1, 0, "stones"), item(1, 1, "small ones"), item(2, 0, "first"), item(2, 1, "one"), item(2, 1, "two"), item(2, 0, "second"), item(3, 0, "anew"),
        r#"<w:p><w:pPr><w:pStyle w:val="Own"/></w:pPr><w:r><w:t>Numbers</w:t></w:r></w:p>"#.into(),
        table,
        drawing("rId5"),
        r#"<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:bCs/><w:rtl/></w:rPr><w:t>رودخانه</w:t></w:r><w:r><w:rPr><w:rtl/></w:rPr><w:t xml:space="preserve"> در بهار بالا آمد.</w:t></w:r></w:p>"#.into(),
        r#"<w:p><w:r><w:t>Beside it.</w:t></w:r><w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor><wp:extent cx="100" cy="100"/><a:graphic><a:graphicData><wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:t>In a frame</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent><w:p><w:r><w:t>In a frame</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>"#.into(),
        r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="100" cy="100"/><a:graphic><a:graphicData><c:chart r:id="rId6"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#.into(),
    ].concat()
}

const CHART: &str = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:title><c:tx><c:rich><a:p><a:r><a:t>Height of the water</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:barChart><c:ser><c:tx><c:strRef><c:strCache><c:pt idx="0"><c:v>Metres</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>April</c:v></c:pt><c:pt idx="1"><c:v>May</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:numCache><c:pt idx="0"><c:v>1.2000000000000002</c:v></c:pt><c:pt idx="1"><c:v>3</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#;

pub fn docx_of(body: &str) -> Vec<u8> {
    zipped(&[
        ("[Content_Types].xml", b"<Types/>"),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "word/document.xml")]).as_bytes()),
        ("docProps/core.xml", CORE.as_bytes()),
        ("word/document.xml", wordy("document", &format!("<w:body>{body}</w:body>")).as_bytes()),
        ("word/styles.xml", wordy("styles", STYLES).as_bytes()),
        ("word/numbering.xml", wordy("numbering", NUMBERING).as_bytes()),
        ("word/footnotes.xml", wordy("footnotes", r#"<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:id="2"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> Measured at noon.</w:t></w:r></w:p></w:footnote>"#).as_bytes()),
        ("word/_rels/document.xml.rels", rels(&[("rId1", "styles", "styles.xml"), ("rId2", "numbering", "numbering.xml"), ("rId3", "footnotes", "footnotes.xml"), ("rId5", "image", "media/image1.png"), ("rId6", "chart", "charts/chart1.xml"), ("rId9", "hyperlink", "https://example.org/a")]).as_bytes()),
        ("word/media/image1.png", &png([440, 220], [60, 120, 200])),
        ("word/charts/chart1.xml", CHART.as_bytes()),
    ])
}

pub fn docx() -> Vec<u8> {
    docx_of(&body())
}

fn cells(row: u32, cells: &[(&str, &str, &str)]) -> String {
    let one = |(column, about, value): &(&str, &str, &str)| format!(r#"<c r="{column}{row}" {about}>{value}</c>"#);
    format!(r#"<row r="{row}">{}</row>"#, cells.iter().map(one).collect::<String>())
}

pub fn xlsx() -> Vec<u8> {
    const MAIN: &str = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main""#;
    let sheet = |view: &str, rows: &str| format!(r#"<?xml version="1.0"?><worksheet {MAIN}><sheetViews><sheetView {view} workbookViewId="0"/></sheetViews><sheetData>{rows}</sheetData></worksheet>"#);
    let first = [
        cells(1, &[("A", r#"t="s""#, "<v>0</v>"), ("B", r#"t="s""#, "<v>1</v>"), ("C", r#"t="s""#, "<v>2</v>"), ("D", r#"t="s""#, "<v>3</v>")]),
        cells(2, &[("A", r#"t="s""#, "<v>4</v>"), ("B", r#"s="1""#, "<f>1000*1.5</f><v>1500.5</v>"), ("C", r#"s="2""#, "<v>0.256</v>"), ("D", r#"s="3""#, "<v>45352</v>")]),
        cells(3, &[("A", r#"t="inlineStr""#, "<is><t>Lamp</t></is>"), ("B", r#"s="1""#, "<v>-20</v>"), ("C", r#"s="2""#, "<v>1</v>"), ("D", r#"s="3""#, "<v>45302</v>")]),
        cells(5, &[("A", r#"t="str""#, "<f>A2</f><v>two\nlines \"here\"</v>"), ("B", r#"t="e""#, "<f>1/0</f><v>#DIV/0!</v>"), ("C", r#"t="b""#, "<v>1</v>"), ("D", r#"s="3""#, "")]),
    ].concat();
    let second = [cells(1, &[("A", r#"t="s""#, "<v>5</v>")]), cells(2, &[("A", r#"t="s""#, "<v>6</v>"), ("B", "", "<v>12</v>"), ("C", r#"s="4""#, "<v>45371</v>")])].concat();
    let strings = ["Name", "Price", "Share", "Day", "Table &amp; chair", "فهرست فروش", "میز"].map(|s| format!("<si><t>{s}</t></si>")).concat();
    zipped(&[
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "xl/workbook.xml")]).as_bytes()),
        ("docProps/core.xml", CORE.as_bytes()),
        ("xl/workbook.xml", format!(r#"<workbook {MAIN} xmlns:r="{RELS}"><bookViews><workbookView activeTab="0"/></bookViews><sheets><sheet name="Sales" sheetId="1" r:id="rId1"/><sheet name="Secret" sheetId="2" state="hidden" r:id="rId2"/><sheet name="فروش" sheetId="3" r:id="rId3"/><sheet name="Empty" sheetId="4" r:id="rId4"/></sheets></workbook>"#).as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels(&[("rId1", "worksheet", "worksheets/sheet1.xml"), ("rId2", "worksheet", "worksheets/sheet2.xml"), ("rId3", "worksheet", "worksheets/sheet3.xml"), ("rId4", "worksheet", "worksheets/sheet4.xml"), ("rId5", "styles", "styles.xml"), ("rId6", "sharedStrings", "sharedStrings.xml")]).as_bytes()),
        ("xl/styles.xml", format!(r##"<styleSheet {MAIN}><numFmts count="3"><numFmt numFmtId="164" formatCode="#,##0.00\ &quot;€&quot;;[Red]\-#,##0.00\ &quot;€&quot;"/><numFmt numFmtId="165" formatCode="dd/mm/yyyy"/><numFmt numFmtId="166" formatCode="[$-fa-IR,16]yyyy/mm/dd;@"/></numFmts><fonts><font/></fonts><fills><fill/></fills><borders><border/></borders><cellXfs><xf numFmtId="0"/><xf numFmtId="164" applyNumberFormat="1"/><xf numFmtId="10" applyNumberFormat="1"/><xf numFmtId="165" applyNumberFormat="1"/><xf numFmtId="166" applyNumberFormat="1"/></cellXfs></styleSheet>"##).as_bytes()),
        ("xl/sharedStrings.xml", format!("<sst {MAIN}>{strings}</sst>").as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet("", &first).as_bytes()),
        ("xl/worksheets/sheet2.xml", sheet("", &cells(1, &[("A", "", "<v>1</v>")])).as_bytes()),
        ("xl/worksheets/sheet3.xml", sheet(r#"rightToLeft="1""#, &second).as_bytes()),
        ("xl/worksheets/sheet4.xml", sheet("", "").as_bytes()),
    ])
}

/// As Excel wrote them before 2007: records of a number, a length and what is in them.
pub fn xls() -> Vec<u8> {
    let record = |kind: u16, body: &[u8]| [&kind.to_le_bytes()[..], &(body.len() as u16).to_le_bytes(), body].concat();
    let begin = |kind: u16| record(0x0809, &[&0x0600u16.to_le_bytes()[..], &kind.to_le_bytes(), &[0; 12]].concat());
    let at = |row: u16, column: u16, style: u16| [row.to_le_bytes(), column.to_le_bytes(), style.to_le_bytes()].concat();
    let label = |row, column, text: &str| {
        let letters: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        record(0x0204, &[&at(row, column, 0)[..], &(text.encode_utf16().count() as u16).to_le_bytes(), &[1], &letters].concat())
    };
    let number = |row, column, style, value: f64| record(0x0203, &[&at(row, column, style)[..], &value.to_le_bytes()].concat());
    let sheet = [begin(0x10), label(0, 0, "Name"), label(0, 1, "تعداد"), label(1, 0, "میز"), number(1, 1, 0, 12.5), number(2, 1, 1, 45292.0), record(0x0A, &[])].concat();
    let style = |format: u16| record(0x00E0, &[&0u16.to_le_bytes()[..], &format.to_le_bytes(), &[0; 16]].concat());
    let head = |from: u32| [begin(0x05), record(0x0042, &1200u16.to_le_bytes()), style(0), style(14), record(0x0085, &[&from.to_le_bytes()[..], &[0, 0, 3, 0], b"Old"].concat()), record(0x0A, &[])].concat();
    let long = head(0).len() as u32;
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    file.create_stream("/Workbook").unwrap().write_all(&[head(long), sheet].concat()).unwrap();
    file.flush().unwrap();
    file.into_inner().into_inner()
}

pub fn locked() -> Vec<u8> {
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    file.create_stream("/EncryptedPackage").unwrap().write_all(&[7; 5000]).unwrap();
    file.flush().unwrap();
    file.into_inner().into_inner()
}

/// The same table as records, in a container.
pub fn xlsb() -> Vec<u8> {
    let record = |kind: u16, body: &[u8]| {
        let mut out = if kind < 0x80 { vec![kind as u8] } else { vec![(kind & 0x7F) as u8 | 0x80, (kind >> 7) as u8] };
        let mut long = body.len();
        loop {
            out.push((long & 0x7F) as u8 | if long > 0x7F { 0x80 } else { 0 });
            long >>= 7;
            if long == 0 { break }
        }
        out.extend(body);
        out
    };
    let text = |t: &str| [&(t.encode_utf16().count() as u32).to_le_bytes()[..], &t.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>()].concat();
    let book = [record(0x83, &[]), record(0x8F, &[]), record(0x9C, &[&0u32.to_le_bytes()[..], &1u32.to_le_bytes(), &text("rId1"), &text("Binary")].concat()), record(0x90, &[]), record(0x84, &[])].concat();
    let row = |n: u32| record(0x00, &[&n.to_le_bytes()[..], &[0; 13]].concat());
    let at = |column: u32| [column.to_le_bytes(), [0; 4]].concat();
    let sheet = [
        record(0x81, &[]), record(0x94, &[0u32, 1, 0, 1].iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>()), record(0x91, &[]),
        row(0), record(0x06, &[at(0), text("Name")].concat()), record(0x06, &[at(1), text("Weight")].concat()),
        row(1), record(0x06, &[at(0), text("سنگ")].concat()), record(0x05, &[at(1), 2.5f64.to_le_bytes().to_vec()].concat()),
        record(0x92, &[]), record(0x82, &[]),
    ].concat();
    zipped(&[
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "xl/workbook.bin")]).as_bytes()),
        ("xl/workbook.bin", &book),
        ("xl/_rels/workbook.bin.rels", rels(&[("rId1", "worksheet", "worksheets/sheet1.bin")]).as_bytes()),
        ("xl/worksheets/sheet1.bin", &sheet),
    ])
}

pub fn pptx() -> Vec<u8> {
    let around = |tag: &str, about: &str, inside: &str| format!(r#"<p:{tag} {about} xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="{RELS}">{inside}</p:{tag}>"#);
    let shape = |place: &str, text: &str| format!(r#"<p:sp><p:nvSpPr><p:cNvPr id="1" name="x"/><p:cNvSpPr/><p:nvPr>{place}</p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/>{text}</p:txBody></p:sp>"#);
    let slide = |about: &str, shapes: &str| around("sld", about, &format!("<p:cSld><p:spTree>{shapes}</p:spTree></p:cSld>"));
    let line = |about: &str, text: &str| format!(r#"<a:p>{about}<a:r><a:rPr lang="en-US"/><a:t>{text}</a:t></a:r></a:p>"#);
    let body = r#"<p:ph type="body" idx="1"/>"#;
    let one = slide("", &[
        shape(body, &[line("", "Water rose"), line(r#"<a:pPr lvl="1"/>"#, "twice in May"), line("<a:pPr><a:buNone/></a:pPr>", "No sign here"), line(r#"<a:pPr><a:buAutoNum type="romanUcPeriod"/></a:pPr>"#, "first"), line(r#"<a:pPr><a:buAutoNum type="romanUcPeriod"/></a:pPr>"#, "second")].concat()),
        shape(r#"<p:ph type="title"/>"#, "<a:p><a:r><a:t>Rivers</a:t></a:r><a:br/><a:r><a:t>and lakes</a:t></a:r></a:p>"),
        shape(r#"<p:ph type="sldNum" idx="12"/>"#, r#"<a:p><a:fld type="slidenum" id="{1}"><a:t>1</a:t></a:fld></a:p>"#),
        r#"<p:pic><p:nvPicPr><p:cNvPr id="4" name="p" descr="Map"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId3"/></p:blipFill><p:spPr><a:xfrm><a:ext cx="3251200" cy="1625600"/></a:xfrm></p:spPr></p:pic>"#.into(),
    ].concat());
    let two = slide(r#"show="0""#, &[
        shape("", r#"<a:p><a:r><a:rPr b="1"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:hlinkClick r:id="rId5" action="ppaction://hlinksldjump"/></a:rPr><a:t>Back to the first</a:t></a:r></a:p>"#),
        r#"<p:graphicFrame><p:nvGraphicFramePr/><a:graphic><a:graphicData uri="t"><a:tbl><a:tblPr firstRow="1"/><a:tr h="1"><a:tc><a:txBody><a:p><a:r><a:t>Lake</a:t></a:r></a:p></a:txBody></a:tc><a:tc><a:txBody><a:p><a:r><a:t>Depth</a:t></a:r></a:p></a:txBody></a:tc></a:tr><a:tr h="1"><a:tc><a:txBody><a:p><a:r><a:t>دریاچه</a:t></a:r></a:p></a:txBody></a:tc><a:tc><a:txBody><a:p><a:r><a:t>16</a:t></a:r></a:p></a:txBody></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#.replace("txBody", "TXT"),
        r#"<p:grpSp><p:grpSpPr/><p:sp><p:nvSpPr><p:nvPr/></p:nvSpPr><p:txBody><a:p><a:r><a:t>In a group</a:t></a:r></a:p></p:txBody></p:sp></p:grpSp>"#.into(),
    ].concat()).replace("a:TXT", "a:txBody");
    let layout = around("sldLayout", "", &format!("<p:cSld><p:spTree>{}</p:spTree></p:cSld>", shape(body, "<a:lstStyle/>")));
    let master = around("sldMaster", "", r#"<p:txStyles><p:bodyStyle><a:lvl1pPr><a:buChar char="•"/></a:lvl1pPr><a:lvl2pPr><a:buChar char="–"/></a:lvl2pPr></p:bodyStyle></p:txStyles>"#);
    let notes = around("notes", "", &format!("<p:cSld><p:spTree>{}</p:spTree></p:cSld>", shape(body, &line("", "Speak slowly."))));
    zipped(&[
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "ppt/presentation.xml")]).as_bytes()),
        ("docProps/core.xml", CORE.as_bytes()),
        ("ppt/presentation.xml", around("presentation", "", r#"<p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId3"/></p:sldIdLst>"#).as_bytes()),
        ("ppt/_rels/presentation.xml.rels", rels(&[("rId2", "slide", "slides/slide7.xml"), ("rId3", "slide", "slides/slide2.xml")]).as_bytes()),
        ("ppt/slides/slide7.xml", one.as_bytes()),
        ("ppt/slides/_rels/slide7.xml.rels", rels(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"), ("rId2", "notesSlide", "../notesSlides/notesSlide1.xml"), ("rId3", "image", "../media/image1.png")]).as_bytes()),
        ("ppt/slides/slide2.xml", two.as_bytes()),
        ("ppt/slides/_rels/slide2.xml.rels", rels(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"), ("rId5", "slide", "slide7.xml")]).as_bytes()),
        ("ppt/slideLayouts/slideLayout1.xml", layout.as_bytes()),
        ("ppt/slideLayouts/_rels/slideLayout1.xml.rels", rels(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")]).as_bytes()),
        ("ppt/slideMasters/slideMaster1.xml", master.as_bytes()),
        ("ppt/notesSlides/notesSlide1.xml", notes.as_bytes()),
        ("ppt/media/image1.png", &png([512, 256], [40, 150, 90])),
    ])
}

const SPACES: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:presentation="urn:oasis:names:tc:opendocument:xmlns:presentation:1.0""#;

fn open_file(kind: &str, automatic: &str, body: &str) -> Vec<u8> {
    let styles = format!(r#"<office:document-styles {SPACES}><office:styles><style:default-style style:family="paragraph"><style:text-properties fo:font-size="12pt"/></style:default-style><style:style style:name="Standard" style:family="paragraph"/><style:style style:name="Strong" style:family="text"><style:text-properties fo:font-weight="bold" style:font-weight-complex="bold"/></style:style><text:list-style style:name="Numbers"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."/><text:list-level-style-number text:level="2" style:num-format="a" style:num-suffix=")"/></text:list-style></office:styles></office:document-styles>"#);
    let content = format!(r#"<office:document-content {SPACES}><office:automatic-styles>{automatic}</office:automatic-styles><office:body>{body}</office:body></office:document-content>"#);
    let meta = format!(r#"<office:document-meta {SPACES} xmlns:dc="http://purl.org/dc/elements/1.1/"><office:meta><dc:title>Open report</dc:title><dc:creator>Sara</dc:creator></office:meta></office:document-meta>"#);
    zipped(&[
        ("mimetype", format!("application/vnd.oasis.opendocument.{kind}").as_bytes()), ("content.xml", content.as_bytes()), ("styles.xml", styles.as_bytes()), ("meta.xml", meta.as_bytes()),
        ("Pictures/1.png", &png([300, 200], [200, 120, 40])), ("META-INF/manifest.xml", b"<manifest/>"),
    ])
}

pub fn odt() -> Vec<u8> {
    open_file("text", r##"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:text-align="center"/></style:style><style:style style:name="T1" style:family="text"><style:text-properties fo:color="#c00000" fo:font-style="italic"/></style:style>"##, r##"<office:text><text:tracked-changes><text:changed-region><text:deletion><text:p>gone</text:p></text:deletion></text:changed-region></text:tracked-changes>
        <text:h text:style-name="H" text:outline-level="1"><text:bookmark-start text:name="top"/>Open words</text:h>
        <text:p text:style-name="P1">Some <text:span text:style-name="Strong">strong</text:span> and
            <text:span text:style-name="T1">red</text:span><text:s text:c="2"/>ones<text:note text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>A small remark.</text:p></text:note-body></text:note>.</text:p>
        <text:p>To <text:a xlink:href="#top|outline">the top</text:a> or <text:a xlink:href="https://example.org/">the web</text:a>.</text:p>
        <text:list text:style-name="Numbers"><text:list-item><text:p>one</text:p><text:list><text:list-item><text:p>deeper</text:p></text:list-item></text:list></text:list-item><text:list-item><text:p>two</text:p></text:list-item></text:list>
        <text:list><text:list-item><text:p>a dot</text:p></text:list-item></text:list>
        <table:table><table:table-header-rows><table:table-row><table:table-cell><text:p>Name</text:p></table:table-cell><table:table-cell><text:p>Two</text:p></table:table-cell></table:table-row></table:table-header-rows><table:table-row><table:table-cell table:number-columns-spanned="2"><text:p>both</text:p></table:table-cell><table:covered-table-cell/></table:table-row></table:table>
        <text:p><draw:frame svg:width="6cm" svg:height="4cm"><draw:image xlink:href="Pictures/1.png"/><svg:desc>A field</svg:desc></draw:frame></text:p>
        <text:p>این یک نوشتهٔ فارسی است.</text:p></office:text>"##)
}

pub fn ods() -> Vec<u8> {
    open_file("spreadsheet", r#"<style:style style:name="ta1" style:family="table"><style:table-properties table:display="true"/></style:style><style:style style:name="ta2" style:family="table"><style:table-properties table:display="false"/></style:style><style:style style:name="ta3" style:family="table"><style:table-properties table:display="true" style:writing-mode="rl-tb"/></style:style>"#, r#"<office:spreadsheet>
        <table:table table:name="A &amp; B" table:style-name="ta1"><table:table-column table:number-columns-repeated="3"/>
        <table:table-row><table:table-cell><text:p>Name</text:p></table:table-cell><table:table-cell><text:p>Price</text:p></table:table-cell><table:table-cell table:number-columns-repeated="16382"/></table:table-row>
        <table:table-row><table:table-cell><office:annotation><text:p>a remark</text:p></office:annotation><text:p>Tea &lt;green&gt;</text:p><text:p>second line</text:p></table:table-cell><table:table-cell office:value-type="currency" office:value="1234.5"><text:p>1.234,50 €</text:p></table:table-cell></table:table-row>
        <table:table-row table:number-rows-repeated="2"><table:table-cell table:number-columns-repeated="2"><text:p>x</text:p></table:table-cell></table:table-row>
        <table:table-row table:number-rows-repeated="1048500"><table:table-cell table:number-columns-repeated="16384"/></table:table-row></table:table>
        <table:table table:name="Hidden" table:style-name="ta2"><table:table-row><table:table-cell><text:p>1</text:p></table:table-cell></table:table-row></table:table>
        <table:table table:name="فارسی" table:style-name="ta3"><table:table-row><table:table-cell><text:p>یک</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet>"#)
}

pub fn odp() -> Vec<u8> {
    open_file("presentation", r#"<style:style style:name="dp2" style:family="drawing-page"><style:drawing-page-properties presentation:visibility="hidden"/></style:style>"#, r##"<office:presentation>
        <draw:page draw:name="page1"><draw:frame presentation:class="outline" svg:width="10cm" svg:height="5cm"><draw:text-box><text:list><text:list-item><text:p>First point</text:p><text:list><text:list-item><text:p>below it</text:p></text:list-item></text:list></text:list-item></text:list></draw:text-box></draw:frame><draw:frame presentation:class="title"><draw:text-box><text:p>Open slides</text:p></draw:text-box></draw:frame>
        <draw:frame svg:width="8cm" svg:height="5cm"><draw:image xlink:href="Pictures/1.png"><text:p/></draw:image></draw:frame><presentation:notes><draw:frame presentation:class="notes"><draw:text-box><text:p>Say hello.</text:p></draw:text-box></draw:frame></presentation:notes></draw:page>
        <draw:page draw:name="page2" draw:style-name="dp2"><draw:custom-shape><text:p>In a <text:a xlink:href="#page1">shape</text:a></text:p></draw:custom-shape></draw:page></office:presentation>"##)
}

pub fn rtf() -> Vec<u8> {
    let picture: String = png([120, 60], [90, 60, 160]).iter().map(|b| format!("{b:02x}")).collect();
    format!(r#"{{\rtf1\ansi\ansicpg1252\deff0{{\fonttbl{{\f0\fswiss\fcharset0 Calibri;}}{{\f1\fnil\fcharset178 Tahoma;}}{{\f2\fmodern\fcharset0 Consolas;}}}}{{\colortbl ;\red200\green0\blue0;}}{{\stylesheet{{\s0 Normal;}}{{\s1\b\fs32 heading 1;}}}}{{\info{{\title Rich words}}{{\author Sara}}}}{{\*\generator Something 1.0;}}
{{\header not this}}\pard\s1\b\fs32 Rich words\b0\fs22\par
\pard\plain\f0\fs22 Some {{\b bold}}, {{\i\cf1 red}} and caf\'e9 with {{\f2 code}} \u8364? and \u55357?\u56832?.{{\footnote\pard Below it.}}\par
\pard\qc In the middle\par
\pard{{\pntext\f0 1.\tab}}one\par{{\pntext\f0 2.\tab}}two\par
\pard{{\listtext\u8226?\tab}}a dot\par
\pard {{\field{{\*\fldinst HYPERLINK "https://example.org/r"}}{{\fldrslt a link}}}}\par
\trowd\cellx1000\cellx2000\pard\intbl A\cell B\cell\row\trowd\cellx1000\cellx2000\pard\intbl 1\cell 2\cell\row
\pard\rtlpar\qr\f1\rtlch \'d3\'e1\'c7\'e3 \u1583?\u1606?\u1740?\u1575?\par
\pard{{\pict\pngblip\picwgoal1800\pichgoal900 {picture}}}\par}}"#).into_bytes()
}

fn read(bytes: Vec<u8>, name: &str) -> (Reader, Facts) {
    Reader::open(Store::Bytes(bytes), name, &Wish::default()).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn page(bytes: Vec<u8>, name: &str) -> (Page, Facts, Reader) {
    let (mut reader, facts) = read(bytes, name);
    let Answer::Page(page) = reader.answer(Want::Page).unwrap() else { panic!() };
    (page, facts, reader)
}

/// Each block in one line, to be compared.
pub fn told(page: &Page) -> Vec<String> {
    page.blocks.iter().map(|b| {
        let what = match &b.what {
            What::Words(w) => w.text.clone(),
            What::Head(level, w) => format!("{} {}", "#".repeat((*level).into()), w.text),
            What::Table(t) => t.rows.iter().map(|r| r.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join("|")).collect::<Vec<_>>().join(" / "),
            What::Pictures(all) => all.iter().map(|p| format!("<{}>", p.from)).collect(),
            What::Slide(n, hidden, w) => format!("== {n}{} {}", if *hidden { "-" } else { "" }, w.text),
            What::Named(Named::Notes) => "notes:".into(),
            What::Named(_) => "cut".into(),
            What::Fields(all) => all.iter().map(|(name, w)| format!("{name:?}: {}", w.text)).collect::<Vec<_>>().join("; "),
            What::Line => "---".into(),
            What::Code { .. } => "code".into(),
        };
        let sign = match &b.sign {
            Some(Sign::Dot) => "* ".into(),
            Some(Sign::Number(n)) => format!("{n}. "),
            Some(Sign::Text(t)) => format!("{t} "),
            Some(Sign::Note(n)) => format!("[{n}] "),
            _ => String::new(),
        };
        format!("{}{}{sign}{what}", "> ".repeat(b.quoted.into()), "  ".repeat(b.deep.saturating_sub(1).into()))
    }).collect()
}

/// The looks of a part of the words.
fn look(words: &Words, part: &str) -> Look {
    let at = words.text[..words.text.find(part).unwrap()].chars().count() as u32;
    let mut from = 0;
    words.looks.iter().find(|(long, _)| { from += long; from > at }).unwrap().1
}

fn words(page: &Page, part: &str) -> Words {
    page.blocks.iter().find_map(|b| match &b.what { What::Words(w) | What::Head(_, w) if w.text.contains(part) => Some(w.clone()), _ => None }).unwrap()
}

fn grid(reader: &mut Reader) -> Vec<Vec<String>> {
    while !matches!(reader.answer(Want::Grow), Ok(Answer::Known(k, _)) if k.done) {}
    let Answer::Cells(cells) = reader.answer(Want::Cells { from: 0, count: 100 }).unwrap() else { panic!() };
    cells.into_iter().map(|c| c.1).collect()
}

#[test]
fn a_letter_of_word_is_read() {
    let (page, facts, mut reader) = page(docx(), "a.docx");
    assert_eq!(told(&page), [
        "# The river report", "Banks\u{2003}2", "# Banks", "It rose twice in May, and H2O with it1.", "See the page or that one",
        "* stones", "  * small ones", "1. first", "  1.a) one", "  1.b) two", "2. second", "1. anew", "## Numbers",
        "Place|Spring|Autumn / North|12|30 / |nothing was measured|", "<word/media/image1.png>", "رودخانه در بهار بالا آمد.", "Beside it.", "In a frame",
        "Height of the water", "|Metres / April|1.2 / May|3", "---", "[1] Measured at noon.",
    ]);
    let about = facts.office.unwrap();
    assert_eq!((facts.how, about.format.as_str(), about.title.as_str(), about.author.as_str()), (How::Page, "DOCX", "The river report", "سارا R."));
    let rose = words(&page, "It rose");
    assert!(look(&rose, "twice").strong && !look(&rose, "It").strong);
    assert_eq!((look(&rose, "May").leaning, look(&rose, "May").color, look(&rose, "2O").raised, look(&rose, "1.").raised), (true, Some([192, 0, 0]), -1, 1));
    let to = |w: &Words, part: &str| page.links[look(w, part).link.unwrap() as usize].clone();
    let see = words(&page, "See");
    assert_eq!([to(&see, "the page"), to(&see, "that one"), to(&rose, "1."), to(&words(&page, "Banks\u{2003}"), "Banks")], ["https://example.org/a", "https://example.org/b", "#fn-1", "#_Toc1"]);
    assert_eq!(page.places, [(crate::viewer::page::place_name("_Toc1"), 2), ("fn-1".into(), 21)]);
    // Its headings have the size of headings, and only letters from right to left look at what is for these.
    assert_eq!((look(&words(&page, "Banks"), "Banks").size, look(&words(&page, "رودخانه"), "رودخانه").strong, look(&words(&page, "رودخانه"), "بهار").strong), (0, true, false));
    assert_eq!((page.blocks[0].side, page.blocks[14].side), (Side::Middle, Side::Middle));
    let What::Table(table) = &page.blocks[13].what else { panic!() };
    assert_eq!((table.head, &table.joined[..]), (true, &[(2, 0, true), (2, 2, false)][..]));
    let What::Pictures(all) = &page.blocks[14].what else { panic!() };
    assert!(matches!(&all[..], [Shown { about, size: Some([w, h]), .. }] if about == "A river" && (w - 20.0).abs() < 0.01 && (h - 10.0).abs() < 0.01));
    let Answer::Part(bytes) = reader.answer(Want::Part("word/media/image1.png".into())).unwrap() else { panic!() };
    assert_eq!(bytes.chars().map(|c| c as u8).collect::<Vec<_>>(), png([440, 220], [60, 120, 200]));
    assert_eq!(reader.answer(Want::Part("../../secret".into())), Err(Trouble::Missing));
}

#[test]
fn tables_of_excel_show_what_excel_shows() {
    let (mut reader, facts) = read(xlsx(), "a.xlsx");
    let about = facts.office.unwrap();
    assert_eq!((facts.how, about.sheets.join(","), about.sheet, about.hidden, about.rtl), (How::Grid, "Sales,فروش,Empty".into(), 0, 1, None));
    assert_eq!(facts.head.unwrap(), ["Name", "Price", "Share", "Day"]);
    assert_eq!(grid(&mut reader), [
        vec!["Table & chair", "1,500.50 €", "25.60%", "01/03/2024"], vec!["Lamp", "-20.00 €", "100.00%", "11/01/2024"], vec![""], vec!["two\nlines \"here\"", "#DIV/0!", "TRUE"],
    ]);
    // By the day itself, and not by how it is written.
    reader.answer(Want::Sort(Some((3, false)))).unwrap();
    assert_eq!(grid(&mut reader)[..2].iter().map(|r| r[3].as_str()).collect::<Vec<_>>(), ["11/01/2024", "01/03/2024"]);
    reader.answer(Want::Sort(Some((1, true)))).unwrap();
    assert_eq!(grid(&mut reader)[1][1], "1,500.50 €", "words stand before numbers when the order is turned round");
    let open = |sheet| Reader::open(Store::Bytes(xlsx()), "a.xlsx", &Wish { sheet: Some(sheet), ..Default::default() }).unwrap();
    let (mut reader, facts) = open(1);
    // A title alone is no name of a column.
    assert_eq!((facts.head, facts.office.unwrap().rtl), (None, Some(true)));
    assert_eq!(grid(&mut reader), [vec!["فهرست فروش", "", ""], vec!["میز", "12", "1403/01/01"]]);
    let (mut reader, _) = open(2);
    assert!(grid(&mut reader).is_empty());
    assert_eq!(open(99).1.office.unwrap().sheet, 0);
}

#[test]
fn older_and_other_tables() {
    let (mut reader, facts) = read(xls(), "a.xls");
    assert_eq!((facts.office.unwrap().sheets, facts.head.unwrap()), (vec!["Old".to_owned()], vec!["Name".to_owned(), "تعداد".into()]));
    assert_eq!(grid(&mut reader), [vec!["میز", "12.5"], vec!["", "2024-01-01"]]);
    let (mut reader, facts) = read(xlsb(), "a.xlsb");
    assert_eq!((facts.office.unwrap().format, facts.head.unwrap()), ("XLSB".into(), vec!["Name".to_owned(), "Weight".into()]));
    assert_eq!(grid(&mut reader), [["سنگ", "2.5"]]);
    let (mut reader, facts) = read(ods(), "a.ods");
    let about = facts.office.unwrap();
    assert_eq!((about.sheets, about.hidden, about.rtl), (vec!["A & B".to_owned(), "فارسی".into()], 1, Some(false)));
    assert_eq!(grid(&mut reader), [vec!["Tea <green>\nsecond line", "1.234,50 €"], vec!["x", "x"], vec!["x", "x"]]);
    // Many programs give this name to what is none.
    let (mut reader, facts) = read(b"a\tb\n1\t2\n".to_vec(), "a.xls");
    assert_eq!((facts.how, grid(&mut reader)), (How::Grid, vec![vec!["1".to_owned(), "2".into()]]));
    assert_eq!(told(&page(b"<html><table border=1><tr><td>1</td><td>2</td></tr><tr><td>3</td><td>4</td></tr></table></html>".to_vec(), "a.xls").0), ["1|2 / 3|4"]);
}

#[test]
fn slides_come_in_their_order() {
    let (page, facts, _) = page(pptx(), "a.pptx");
    assert_eq!(told(&page), [
        "== 1 Rivers and lakes", "* Water rose", "  * twice in May", "No sign here", "I. first", "II. second", "<ppt/media/image1.png>", "> notes:", "> Speak slowly.",
        "== 2- ", "Back to the first", "Lake|Depth / دریاچه|16", "In a group",
    ]);
    assert_eq!(facts.office.unwrap().slides, 2);
    let back = look(&words(&page, "Back"), "Back");
    assert_eq!((page.links[back.link.unwrap() as usize].as_str(), back.strong, back.color), ("#slide-1", true, Some([255, 0, 0])));
    assert_eq!(page.places, [("slide-1".to_owned(), 0), ("slide-2".into(), 9)]);
}

#[test]
fn files_of_libreoffice_are_read() {
    let (letter, facts, mut reader) = page(odt(), "a.odt");
    assert_eq!(told(&letter), [
        "# Open words", "Some strong and red\u{A0}\u{A0}ones1.", "To the top or the web.", "1. one", "  a) deeper", "2. two", "* a dot", "Name|Two / both|", "<Pictures/1.png>",
        "این یک نوشتهٔ فارسی است.", "---", "[1] A small remark.",
    ]);
    assert_eq!((facts.office.unwrap().title.as_str(), letter.blocks[1].side), ("Open report", Side::Middle));
    let some = words(&letter, "Some");
    assert!(look(&some, "strong").strong && look(&some, "red").leaning && look(&some, "red").color == Some([192, 0, 0]));
    assert!(reader.answer(Want::Part("Pictures/1.png".into())).is_ok());
    let (slides, facts, _) = page(odp(), "a.odp");
    assert_eq!(told(&slides), ["== 1 Open slides", "* First point", "  * below it", "<Pictures/1.png>", "> notes:", "> Say hello.", "== 2- ", "In a shape"]);
    assert_eq!((facts.office.unwrap().slides, slides.links.clone()), (2, vec!["#page1".to_owned()]));
}

#[test]
fn rich_text_is_read() {
    let (page, facts, mut reader) = page(rtf(), "a.rtf");
    assert_eq!(told(&page), [
        "# Rich words", "Some bold, red and café with code € and 😀.1", "In the middle", "1. one", "2. two", "* a dot", "a link", "A|B / 1|2", "سلام دنیا", "<picture1.png>", "---", "[1] Below it.",
    ]);
    let about = facts.office.unwrap();
    assert_eq!((about.title.as_str(), about.author.as_str(), page.links.clone()), ("Rich words", "Sara", vec!["#fn-1".to_owned(), "https://example.org/r".into()]));
    let some = words(&page, "Some");
    assert!(look(&some, "bold").strong && look(&some, "red").color == Some([200, 0, 0]) && look(&some, "code").code && !look(&some, "café").strong);
    assert!(matches!(reader.answer(Want::Part("picture1.png".into())), Ok(Answer::Part(b)) if b.len() > 100));
}

#[test]
fn damaged_locked_and_other_files_are_told_apart() {
    let why = |bytes: Vec<u8>, name: &str| Reader::open(Store::Bytes(bytes), name, &Wish::default()).err();
    assert_eq!([why(locked(), "a.docx"), why(locked(), "a.xlsx"), why(b"PK\x03\x04rest".to_vec(), "a.docx"), why(Vec::new(), "a.docx")], [Some(Trouble::Locked), Some(Trouble::Locked), Some(Trouble::Damaged), Some(Trouble::Empty)]);
    let other = zipped(&[("a.txt", b"x")]);
    assert_eq!([why(other.clone(), "a.docx"), why(other, "a.bin")], [Some(Trouble::Damaged), Some(Trouble::Unknown)]);
    let secret = zipped(&[("mimetype", b"application/vnd.oasis.opendocument.text"), ("content.xml", b"\x01\x02"), ("META-INF/manifest.xml", b"<m:manifest><m:encryption-data/></m:manifest>")]);
    assert_eq!(why(secret, "a.odt"), Some(Trouble::Locked));
    // What is in it decides, and not its name.
    assert_eq!(read(docx(), "a.xlsx").1.how, How::Page);
    assert_eq!(read(b"only words".to_vec(), "a.docx").1.how, How::Lines);
}

#[test]
fn cut_and_changed_files_do_no_harm() {
    let all = [(docx(), "a.docx"), (xlsx(), "a.xlsx"), (xls(), "a.xls"), (xlsb(), "a.xlsb"), (pptx(), "a.pptx"), (odt(), "a.odt"), (ods(), "a.ods"), (odp(), "a.odp"), (rtf(), "a.rtf")];
    let mut random = 7u32;
    let mut next = |most: usize| {
        random = random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (random >> 8) as usize % most.max(1)
    };
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let mut fell = Vec::new();
    for (bytes, name) in &all {
        for n in 0..60 {
            let mut bad = bytes.clone();
            if n % 3 == 0 {
                bad.truncate(next(bytes.len()));
            } else {
                (0..1 + n % 9).for_each(|_| { let at = next(bytes.len()); bad[at] = next(256) as u8; });
            }
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if let Ok((mut reader, facts)) = Reader::open(Store::Bytes(bad), name, &Wish::default()) {
                    if facts.how == How::Page { let _ = reader.answer(Want::Page); } else { let _ = reader.answer(Want::Cells { from: 0, count: 50 }); }
                }
            }));
            if done.is_err() {
                fell.push(format!("{name} {n}"));
            }
        }
    }
    std::panic::set_hook(hook);
    // The process that reads catches those of the libraries, but the ones here have none.
    assert!(fell.iter().all(|f| f.starts_with("a.xls")), "{fell:?}");
}

#[test]
fn small_files_that_become_large_have_an_end() {
    // Rows that are only said to be there.
    let many = r#"<office:spreadsheet><table:table table:name="A"><table:table-row table:number-rows-repeated="4000000000"><table:table-cell table:number-columns-repeated="4000000000"><text:p>0123456789</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet>"#;
    let begun = std::time::Instant::now();
    assert_eq!(Reader::open(Store::Bytes(open_file("spreadsheet", "", many)), "a.ods", &Wish::default()).err(), Some(Trouble::TooLarge));
    // Far away cells are not filled up to.
    let far = r#"<w:p><w:r><w:t>a</w:t></w:r></w:p>"#.repeat(60_000);
    let (page, ..) = page(docx_of(&far), "a.docx");
    assert_eq!((page.blocks.len(), &page.blocks.last().unwrap().what), (crate::viewer::page::MOST + 1, &What::Named(Named::Cut)));
    // One within the other, without end.
    let deep = format!("{}{}{}", "<w:tbl><w:tr><w:tc>".repeat(150), "<w:p><w:r><w:t>x</w:t></w:r></w:p>", "</w:tc></w:tr></w:tbl>".repeat(150));
    let _ = Reader::open(Store::Bytes(docx_of(&deep)), "a.docx", &Wish::default());
    let _ = Reader::open(Store::Bytes([b"{\\rtf1".to_vec(), b"{".repeat(100_000), b"x".to_vec()].concat()), "a.rtf", &Wish::default());
    assert!(begun.elapsed().as_secs() < 30, "{:?}", begun.elapsed());
}

/// `TOOLBOX_SAMPLES` is a folder that gets one of each, to be looked at.
#[test]
#[ignore = "it only writes files"]
fn samples_are_written() {
    let folder = std::path::PathBuf::from(std::env::var("TOOLBOX_SAMPLES").unwrap());
    for (name, bytes) in [("1 letter.docx", docx()), ("2 table.xlsx", xlsx()), ("3 slides.pptx", pptx()), ("4 open.odt", odt()), ("5 open.ods", ods()), ("6 open.odp", odp()), ("7 rich.rtf", rtf()), ("8 old.xls", xls()), ("9 locked.docx", locked())] {
        std::fs::write(folder.join(name), bytes).unwrap();
    }
}

/// Prints how long large files take, and how much memory the reader holds at most.
#[test]
#[ignore = "it measures"]
fn what_large_files_cost() {
    fn most() -> u64 {
        use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        let mut all = PROCESS_MEMORY_COUNTERS::default();
        unsafe { GetProcessMemoryInfo(windows::Win32::System::Threading::GetCurrentProcess(), &mut all, size_of::<PROCESS_MEMORY_COUNTERS>() as u32) }.unwrap();
        all.PeakWorkingSetSize as u64 >> 20
    }
    let changed = |bytes: Vec<u8>, part: &str, with: &[u8]| {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut all = Vec::new();
        for n in 0..zip.len() {
            let mut one = zip.by_index(n).unwrap();
            let mut inside = Vec::new();
            std::io::Read::read_to_end(&mut one, &mut inside).unwrap();
            let name = one.name().unwrap().into_owned();
            let inside = if name == part { with.to_vec() } else { inside };
            all.push((name, inside));
        }
        zipped(&all.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect::<Vec<_>>())
    };
    let mut rows = String::from(r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#);
    for r in 1..=200_000u32 {
        rows += &cells(r, &[("A", r#"t="s""#, "<v>4</v>"), ("B", r#"s="1""#, &format!("<v>{}</v>", r as f64 * 1.37)), ("C", r#"s="2""#, "<v>0.5</v>"), ("D", r#"s="3""#, &format!("<v>{}</v>", 40_000 + r % 5000)), ("E", "", "<v>7</v>"), ("F", "", "<v>8.25</v>"), ("G", "", "<v>9</v>"), ("H", "", "<v>10</v>")]);
    }
    rows += "</sheetData></worksheet>";
    let book = changed(xlsx(), "xl/worksheets/sheet1.xml", rows.as_bytes());
    drop(rows);
    let letter = docx_of(&body().repeat(400));
    for (name, bytes) in [("a.docx", letter), ("a.xlsx", book)] {
        let (long, begun) = (bytes.len(), std::time::Instant::now());
        let (mut reader, facts) = read(bytes, name);
        let open = begun.elapsed();
        if facts.how == How::Page {
            let Answer::Page(page) = reader.answer(Want::Page).unwrap() else { panic!() };
            println!("{name} of {} KB: {open:?}, {} blocks, at most {} MB", long >> 10, page.blocks.len(), most());
        } else {
            let begun = std::time::Instant::now();
            reader.answer(Want::Sort(Some((1, true)))).unwrap();
            println!("{name} of {} KB: {open:?}, sorted after {:?}, at most {} MB", long >> 10, begun.elapsed(), most());
        }
    }
}
