use mapkit::{Atlas, Cell, Document, Layer, Map, encode_rgba};
use std::{fs, path::Path, process::Command};

fn report(dir: &Path, from: &str, to: &str, html: &str, status: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_mapcheck"))
        .current_dir(dir)
        .args(["diff", "--html", html, from, to])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    fs::read_to_string(dir.join(html)).unwrap()
}

fn payload(html: &str) -> serde_json::Value {
    let data = html
        .split_once("id=\"data\"")
        .unwrap()
        .1
        .split_once('>')
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    serde_json::from_str(data).unwrap()
}

#[test]
fn offline_html_encodes_untrusted_fields_and_never_clobbers_a_report() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let a = Map::demo();
    Document::new(a.clone())
        .save_as(&dir.join("до.tmx"))
        .unwrap();
    let same = report(dir, "до.tmx", "до.tmx", "равны.html", 0);
    assert!(same.contains("<h1>Карты совпадают</h1>"));
    assert_eq!(payload(&same)["delta"]["tiles"], serde_json::json!([]));
    let mut b = a.clone();
    let mut point = b.marker(1).unwrap().clone();
    point.cell = Cell::new(4, 3);
    let text = r#"</script><img src=x onerror=alert(1)> & {{SCRIPT}}"#;
    point.fields.insert("label".into(), text.into());
    b.update_marker(point).unwrap();
    b.remove_marker(2);
    b.add_marker(Cell::new(6, 7)).unwrap();
    let mut atlas = b.atlas().pixels().to_vec();
    atlas[0] ^= 1;
    let file = dir.join("other.png");
    fs::write(&file, encode_rgba(64, 32, &atlas).unwrap()).unwrap();
    b.set_atlas(Atlas::open(&file).unwrap());
    Document::new(b).save_as(&dir.join("после.tmx")).unwrap();
    let path = dir.join("после.tmx");
    let xml = fs::read_to_string(&path)
        .unwrap()
        .replace("survey_b", "survey_a");
    fs::write(&path, xml).unwrap();
    let html = report(dir, "до.tmx", "после.tmx", "изменения.html", 1);
    let pack = payload(&html);
    assert!(html.contains("default-src 'none'"));
    assert!(!html.contains("<img") && !html.contains("innerHTML") && !html.contains("fetch("));
    assert_eq!(html.matches("</script>").count(), 2);
    assert!(!html.contains(dir.to_str().unwrap()));
    assert_eq!(pack["changed_pixels"], 1);
    let markers = pack["delta"]["markers"].as_array().unwrap();
    assert_eq!(markers[0]["after"]["fields"]["label"], text);
    assert_eq!(markers[0]["after"]["cell"]["x"], 4);
    assert!(markers[1]["after"].is_null());
    assert_eq!(markers[0]["after"]["name"], markers[2]["after"]["name"]);
    assert_ne!(markers[0]["id"], markers[2]["id"]);
    assert!(markers[3]["before"].is_null());
    assert_eq!(report(dir, "до.tmx", "до.tmx", "изменения.html", 2), html);
}

#[test]
fn report_covers_the_maximum_canvas_and_resize_boundaries() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    Document::new(Map::new(3, 3).unwrap())
        .save_as(&dir.join("small.tmx"))
        .unwrap();
    let mut large = Map::new(128, 128).unwrap();
    large.paint(Layer::Walls, Cell::new(127, 127), true);
    Document::new(large)
        .save_as(&dir.join("large.tmx"))
        .unwrap();
    let html = report(dir, "small.tmx", "large.tmx", "map.html", 1);
    let doc = payload(&html);
    let tiles = doc["delta"]["tiles"].as_array().unwrap();
    assert_eq!(tiles.len(), 2 * (128 * 128 - 9));
    assert_eq!(tiles.last().unwrap()["after"], 2);
    assert!(tiles.last().unwrap()["before"].is_null());
    assert!(html.contains("ResizeObserver") && html.contains("aria-activedescendant"));
}
