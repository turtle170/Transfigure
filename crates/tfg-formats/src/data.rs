//! Structured-data conversions through a common JSON value model.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use serde_json::{Map, Number, Value};
use tfg_core::{BoxError, Converter, EdgeSpec, Format, Options};

pub const FORMATS: &[&str] = &[
    "json", "yaml", "toml", "csv", "xml", "ron", "msgpack", "cbor",
];

pub struct Data;

impl Converter for Data {
    fn name(&self) -> &'static str {
        "data"
    }

    fn edges(&self) -> Vec<EdgeSpec> {
        let mut v = Vec::new();
        for &from in FORMATS {
            for &to in FORMATS {
                if from == to {
                    continue;
                }
                v.push(match to {
                    "csv" => EdgeSpec::new(from, to, 30)
                        .lossy()
                        .note("CSV is flat: nested values become JSON text"),
                    "toml" => EdgeSpec::new(from, to, 12)
                        .lossy()
                        .note("TOML has no null: null values are dropped"),
                    "xml" => EdgeSpec::new(from, to, 20)
                        .lossy()
                        .note("XML stores everything as text"),
                    _ => EdgeSpec::new(from, to, 5),
                });
            }
        }
        v
    }

    fn convert(
        &self,
        from: &Format,
        to: &Format,
        input: &Path,
        output: &Path,
        _opts: &Options,
    ) -> Result<(), BoxError> {
        let value = read(from.id, input)?;
        write(to.id, &value, output)
    }
}

/// Parse `path` as `format` into a JSON value.
pub fn read(format: &str, path: &Path) -> Result<Value, BoxError> {
    let r = BufReader::new(File::open(path)?);
    Ok(match format {
        "json" => serde_json::from_reader(r)?,
        "yaml" => serde_yaml_ng::from_reader(r)?,
        "toml" => {
            let mut s = String::new();
            BufReader::new(r).read_to_string(&mut s)?;
            toml_to_json(toml::from_str::<toml::Table>(&s)?.into())
        }
        "csv" => read_csv(r)?,
        "xml" => {
            let mut s = String::new();
            BufReader::new(r).read_to_string(&mut s)?;
            xml::parse(&s)?
        }
        "ron" => ron::de::from_reader(r)?,
        "msgpack" => rmp_serde::from_read(r)?,
        "cbor" => ciborium::from_reader(r)?,
        other => return Err(format!("data backend can't read {other}").into()),
    })
}

/// Write `value` to `path` as `format`.
pub fn write(format: &str, value: &Value, path: &Path) -> Result<(), BoxError> {
    let mut w = BufWriter::new(File::create(path)?);
    match format {
        "json" => {
            serde_json::to_writer_pretty(&mut w, value)?;
            w.write_all(b"\n")?;
        }
        "yaml" => serde_yaml_ng::to_writer(&mut w, value)?,
        "toml" => {
            let table = match json_to_toml(value) {
                Some(toml::Value::Table(t)) => t,
                // TOML needs a table at the top level; wrap anything else.
                Some(other) => toml::Table::from_iter([("items".to_string(), other)]),
                None => toml::Table::new(),
            };
            w.write_all(toml::to_string_pretty(&table)?.as_bytes())?;
        }
        "csv" => write_csv(value, &mut w)?,
        "xml" => w.write_all(xml::render(value)?.as_bytes())?,
        "ron" => {
            let s = ron::ser::to_string_pretty(value, ron::ser::PrettyConfig::default())?;
            w.write_all(s.as_bytes())?;
            w.write_all(b"\n")?;
        }
        "msgpack" => rmp_serde::encode::write_named(&mut w, value)?,
        "cbor" => ciborium::into_writer(value, &mut w)?,
        other => return Err(format!("data backend can't write {other}").into()),
    }
    w.flush()?;
    Ok(())
}

fn toml_to_json(v: toml::Value) -> Value {
    match v {
        toml::Value::String(s) => Value::String(s),
        toml::Value::Integer(i) => Value::Number(i.into()),
        toml::Value::Float(f) => Number::from_f64(f).map_or(Value::Null, Value::Number),
        toml::Value::Boolean(b) => Value::Bool(b),
        toml::Value::Datetime(d) => Value::String(d.to_string()),
        toml::Value::Array(a) => Value::Array(a.into_iter().map(toml_to_json).collect()),
        toml::Value::Table(t) => {
            Value::Object(t.into_iter().map(|(k, v)| (k, toml_to_json(v))).collect())
        }
    }
}

/// `None` for null (TOML can't represent it).
fn json_to_toml(v: &Value) -> Option<toml::Value> {
    Some(match v {
        Value::Null => return None,
        Value::Bool(b) => toml::Value::Boolean(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => toml::Value::Integer(i),
            None => toml::Value::Float(n.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(s) => toml::Value::String(s.clone()),
        Value::Array(a) => toml::Value::Array(a.iter().filter_map(json_to_toml).collect()),
        Value::Object(o) => toml::Value::Table(
            o.iter()
                .filter_map(|(k, v)| json_to_toml(v).map(|v| (k.clone(), v)))
                .collect(),
        ),
    })
}

/// Turn CSV text into a typed value: numbers and booleans are recognised.
fn scalar(s: &str) -> Value {
    match s {
        "true" | "TRUE" | "True" => return Value::Bool(true),
        "false" | "FALSE" | "False" => return Value::Bool(false),
        _ => {}
    }
    // Keep things like ZIP codes and phone numbers ("007", "+44…") as text.
    let leading_zero = s.len() > 1 && s.starts_with('0') && !s.starts_with("0.");
    if !leading_zero && !s.starts_with('+') {
        if let Ok(i) = s.parse::<i64>() {
            return Value::Number(i.into());
        }
        if s.contains(['.', 'e', 'E'])
            && let Ok(f) = s.parse::<f64>()
            && let Some(n) = Number::from_f64(f)
        {
            return Value::Number(n);
        }
    }
    Value::String(s.to_string())
}

fn read_csv(r: impl Read) -> Result<Value, BoxError> {
    let mut rdr = csv::ReaderBuilder::new().flexible(true).from_reader(r);
    let headers: Vec<String> = rdr.headers()?.iter().map(str::to_string).collect();
    let mut rows = Vec::new();
    for rec in rdr.records() {
        let rec = rec?;
        let mut obj = Map::new();
        for (i, field) in rec.iter().enumerate() {
            let key = headers
                .get(i)
                .cloned()
                .unwrap_or_else(|| format!("column{}", i + 1));
            obj.insert(key, scalar(field));
        }
        rows.push(Value::Object(obj));
    }
    Ok(Value::Array(rows))
}

fn cell(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        nested => nested.to_string(),
    }
}

/// Values in `o` that are non-empty lists of objects (candidate CSV tables).
fn record_lists(o: &Map<String, Value>) -> impl Iterator<Item = &Value> {
    o.values().filter(|v| {
        v.as_array()
            .is_some_and(|a| !a.is_empty() && a.iter().all(Value::is_object))
    })
}

fn write_csv(value: &Value, w: &mut impl Write) -> Result<(), BoxError> {
    // Rows: an array of objects is the natural shape; adapt the others.
    let rows: Vec<Map<String, Value>> = match value {
        Value::Array(items) => items
            .iter()
            .map(|it| match it {
                Value::Object(o) => o.clone(),
                other => Map::from_iter([("value".to_string(), other.clone())]),
            })
            .collect(),
        // {"name": …, "people": [{…}, {…}]} → the one list of records is the table.
        Value::Object(o) if record_lists(o).count() == 1 => {
            return write_csv(record_lists(o).next().expect("one list"), w);
        }
        Value::Object(o) => vec![o.clone()],
        other => vec![Map::from_iter([("value".to_string(), other.clone())])],
    };
    let mut headers: Vec<String> = Vec::new();
    for row in &rows {
        for k in row.keys() {
            if !headers.contains(k) {
                headers.push(k.clone());
            }
        }
    }
    let mut wtr = csv::Writer::from_writer(w);
    wtr.write_record(&headers)?;
    for row in &rows {
        wtr.write_record(
            headers
                .iter()
                .map(|h| row.get(h).map(cell).unwrap_or_default()),
        )?;
    }
    wtr.flush()?;
    Ok(())
}

/// A small, predictable XML ↔ value mapping:
/// attributes become `"@name"`, mixed text becomes `"#text"`, repeated child elements
/// become arrays, and the document is `{ "root": … }`.
mod xml {
    use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event};
    use quick_xml::{Reader, Writer};
    use serde_json::{Map, Value};

    use super::BoxError;

    struct Node {
        name: String,
        attrs: Map<String, Value>,
        children: Vec<(String, Value)>,
        text: String,
    }

    impl Node {
        fn new(name: String) -> Self {
            Node {
                name,
                attrs: Map::new(),
                children: Vec::new(),
                text: String::new(),
            }
        }

        fn into_value(self) -> Value {
            let text = self.text.trim().to_string();
            if self.attrs.is_empty() && self.children.is_empty() {
                return Value::String(text);
            }
            let mut obj = self.attrs;
            for (k, v) in self.children {
                match obj.get_mut(&k) {
                    Some(Value::Array(a)) => a.push(v),
                    Some(existing) => {
                        let first = existing.take();
                        *existing = Value::Array(vec![first, v]);
                    }
                    None => {
                        obj.insert(k, v);
                    }
                }
            }
            if !text.is_empty() {
                obj.insert("#text".into(), Value::String(text));
            }
            Value::Object(obj)
        }
    }

    fn entity(name: &str) -> Option<char> {
        Some(match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => return None,
        })
    }

    fn start(e: &BytesStart<'_>) -> Result<Node, BoxError> {
        let mut node = Node::new(e.name().as_ref().to_string());
        for attr in e.attributes() {
            let attr = attr?;
            node.attrs.insert(
                format!("@{}", attr.key.as_ref()),
                Value::String(
                    attr.normalized_value(quick_xml::XmlVersion::Implicit1_0)?
                        .into_owned(),
                ),
            );
        }
        Ok(node)
    }

    pub fn parse(text: &str) -> Result<Value, BoxError> {
        let mut reader = Reader::from_str(text);
        let mut stack: Vec<Node> = Vec::new();
        let mut root: Option<(String, Value)> = None;
        let finish = |node: Node, stack: &mut Vec<Node>, root: &mut Option<(String, Value)>| {
            let name = node.name.clone();
            let v = node.into_value();
            match stack.last_mut() {
                Some(parent) => parent.children.push((name, v)),
                None => *root = Some((name, v)),
            }
        };
        loop {
            match reader.read_event()? {
                Event::Start(e) => stack.push(start(&e)?),
                Event::Empty(e) => {
                    let node = start(&e)?;
                    finish(node, &mut stack, &mut root);
                }
                Event::End(_) => {
                    let node = stack.pop().ok_or("unbalanced XML")?;
                    finish(node, &mut stack, &mut root);
                }
                Event::Text(t) => {
                    if let Some(n) = stack.last_mut() {
                        n.text.push_str(&t.xml10_content());
                    }
                }
                Event::CData(t) => {
                    if let Some(n) = stack.last_mut() {
                        n.text.push_str(&t.xml10_content());
                    }
                }
                Event::GeneralRef(r) => {
                    let c = if r.is_char_ref() {
                        r.resolve_char_ref()?
                    } else {
                        entity(r.as_ref())
                    };
                    let n = stack.last_mut().ok_or("text outside the root element")?;
                    match c {
                        Some(c) => n.text.push(c),
                        None => return Err(format!("unknown XML entity &{};", r.as_ref()).into()),
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        let (name, v) = root.ok_or("the XML document has no root element")?;
        Ok(Value::Object(Map::from_iter([(name, v)])))
    }

    fn valid_name(k: &str) -> bool {
        let mut chars = k.chars();
        matches!(chars.next(), Some(c) if c.is_alphabetic() || c == '_')
            && chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
    }

    fn scalar_text(v: &Value) -> String {
        match v {
            Value::Null => String::new(),
            Value::String(s) => s.clone(),
            other => other.to_string(),
        }
    }

    fn element(w: &mut Writer<Vec<u8>>, name: &str, v: &Value) -> Result<(), BoxError> {
        let name = if valid_name(name) { name } else { "item" };
        match v {
            Value::Array(items) => {
                for it in items {
                    element(w, name, it)?;
                }
            }
            Value::Object(obj) => {
                let mut start = BytesStart::new(name);
                for (k, v) in obj {
                    if let Some(a) = k.strip_prefix('@') {
                        start.push_attribute((a, scalar_text(v).as_str()));
                    }
                }
                let children: Vec<_> = obj.iter().filter(|(k, _)| !k.starts_with('@')).collect();
                if children.is_empty() {
                    w.write_event(Event::Empty(start))?;
                    return Ok(());
                }
                w.write_event(Event::Start(start))?;
                for (k, v) in children {
                    if k == "#text" {
                        w.write_event(Event::Text(BytesText::new(&scalar_text(v))))?;
                    } else {
                        element(w, k, v)?;
                    }
                }
                w.write_event(Event::End(BytesEnd::new(name)))?;
            }
            scalar => {
                let s = scalar_text(scalar);
                if s.is_empty() {
                    w.write_event(Event::Empty(BytesStart::new(name)))?;
                } else {
                    w.write_event(Event::Start(BytesStart::new(name)))?;
                    w.write_event(Event::Text(BytesText::new(&s)))?;
                    w.write_event(Event::End(BytesEnd::new(name)))?;
                }
            }
        }
        Ok(())
    }

    pub fn render(v: &Value) -> Result<String, BoxError> {
        let mut w = Writer::new_with_indent(Vec::new(), b' ', 2);
        w.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)))?;
        match v {
            Value::Object(o) if o.len() == 1 => {
                let (k, v) = o.iter().next().expect("one entry");
                element(&mut w, k, v)?;
            }
            other => element(&mut w, "root", other)?,
        }
        let mut s = String::from_utf8(w.into_inner())?;
        s.push('\n');
        Ok(s)
    }
}

/// Top-level shape, for `tfg info`.
pub fn inspect(format: &str, path: &Path) -> Option<Vec<(String, String)>> {
    let v = read(format, path).ok()?;
    let shape = match &v {
        Value::Array(a) => format!("list of {} item(s)", a.len()),
        Value::Object(o) => format!("table with {} key(s)", o.len()),
        Value::Null => "null".into(),
        _ => "single value".into(),
    };
    Some(vec![("contents".into(), shape)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "name": "Transfigure",
            "version": 1,
            "ratio": 0.5,
            "tags": ["rust", "cli"],
            "nested": {"ok": true, "list": [1, 2, 3]}
        })
    }

    fn round_trip(fmt: &str, v: &Value) -> Value {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join(format!("x.{fmt}"));
        write(fmt, v, &p).unwrap_or_else(|e| panic!("write {fmt}: {e}"));
        read(fmt, &p).unwrap_or_else(|e| panic!("read {fmt}: {e}"))
    }

    #[test]
    fn lossless_formats_round_trip_exactly() {
        for fmt in ["json", "yaml", "toml", "ron", "msgpack", "cbor"] {
            assert_eq!(round_trip(fmt, &sample()), sample(), "{fmt}");
        }
    }

    #[test]
    fn toml_drops_nulls_and_wraps_arrays() {
        assert_eq!(
            round_trip("toml", &json!({"a": null, "b": 1})),
            json!({"b": 1})
        );
        assert_eq!(round_trip("toml", &json!([1, 2])), json!({"items": [1, 2]}));
    }

    #[test]
    fn csv_round_trips_typed_rows() {
        let rows = json!([
            {"id": 1, "name": "Ada", "zip": "007", "active": true, "score": 9.5},
            {"id": 2, "name": "Linus, Jr.", "zip": "123", "active": false, "score": 7.0}
        ]);
        let back = round_trip("csv", &rows);
        assert_eq!(back[0]["zip"], json!("007"), "leading zeros stay text");
        assert_eq!(back[1]["name"], json!("Linus, Jr."), "commas are quoted");
        assert_eq!(back[1]["zip"], json!(123));
        assert_eq!(back[0]["active"], json!(true));
        assert_eq!(back[0]["score"], json!(9.5));
    }

    #[test]
    fn csv_uses_the_single_list_of_records() {
        let doc = json!({"name": "x", "people": [{"id": 1}, {"id": 2}]});
        assert_eq!(round_trip("csv", &doc), json!([{"id": 1}, {"id": 2}]));
    }

    #[test]
    fn csv_flattens_nested_values_to_json_text() {
        let back = round_trip("csv", &json!([{"a": {"b": 1}}]));
        assert_eq!(back[0]["a"], json!("{\"b\":1}"));
    }

    #[test]
    fn xml_round_trip() {
        let v = json!({"library": {
            "@city": "Paris & Lyon",
            "book": [{"@id": "1", "title": "A < B"}, {"@id": "2", "title": "C"}],
            "note": "hello"
        }});
        assert_eq!(round_trip("xml", &v), v);
    }

    #[test]
    fn xml_parses_entities_cdata_and_mixed_text() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.xml");
        std::fs::write(
            &p,
            "<?xml version=\"1.0\"?><a x=\"1\">T &amp; &#65;<b><![CDATA[<raw>]]></b><c/></a>",
        )
        .unwrap();
        let v = read("xml", &p).unwrap();
        assert_eq!(
            v,
            json!({"a": {"@x": "1", "b": "<raw>", "c": "", "#text": "T & A"}})
        );
    }

    #[test]
    fn every_pair_converts_the_sample() {
        let d = tempfile::tempdir().unwrap();
        for &from in FORMATS {
            let src = d.path().join(format!("src.{from}"));
            write(from, &sample(), &src).unwrap();
            for &to in FORMATS {
                let out = d.path().join(format!("{from}-to.{to}"));
                let v = read(from, &src).unwrap_or_else(|e| panic!("{from}: {e}"));
                write(to, &v, &out).unwrap_or_else(|e| panic!("{from}→{to}: {e}"));
                read(to, &out).unwrap_or_else(|e| panic!("reread {from}→{to}: {e}"));
            }
        }
    }
}
