use openidea_android_otoolkit::project::android_resources::{
    ResourceCompletionContext, ResourceType, ResourceWorkspaceIndex, extract_code_resource_refs,
    extract_color_infos, extract_xml_resource_refs, find_code_resource_completion,
    find_xml_resource_completion, format_color_presentations, parse_android_hex_color,
    parse_layout_ids, parse_res_subpath, parse_values_xml,
};
use openidea_plugin::language_features::ColorInfo;
use openidea_plugin::{Position, Range};

#[test]
fn parses_values_xml_and_layout_ids_with_accurate_spans() {
    let values_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<resources>
    <string name="app_name">OToolkit Demo</string>
    <color name="purple_500">#FF6200EE</color>
    <color name="brand_primary">@color/purple_500</color>
    <dimen name="spacing_md">16dp</dimen>
    <bool name="enable_logs">true</bool>
    <integer name="max_retries">3</integer>
    <style name="Theme.Demo" parent="Theme.Material3.DayNight">
        <item name="colorPrimary">@color/brand_primary</item>
    </style>
    <string-array name="tabs">
        <item>Devices</item>
        <item>Logcat</item>
    </string-array>
    <item name="custom_view_id" type="id"/>
</resources>
"#;
    let entries = parse_values_xml(
        "app/src/main/res/values/strings.xml",
        "/work/app/src/main/res/values/strings.xml",
        "",
        values_xml,
    );
    assert!(entries.iter().any(|e| {
        e.res_type == ResourceType::String
            && e.name == "app_name"
            && e.value.as_deref() == Some("OToolkit Demo")
            && e.span.line == 2
    }));
    assert!(entries.iter().any(|e| {
        e.res_type == ResourceType::Color
            && e.name == "purple_500"
            && e.value.as_deref() == Some("#FF6200EE")
    }));
    assert!(entries.iter().any(|e| {
        e.res_type == ResourceType::Dimen
            && e.name == "spacing_md"
            && e.value.as_deref() == Some("16dp")
    }));
    assert!(entries.iter().any(|e| {
        e.res_type == ResourceType::Style
            && e.name == "Theme.Demo"
            && e.value
                .as_deref()
                .is_some_and(|v| v.contains("Theme.Material3.DayNight") && v.contains("1 items"))
    }));
    assert!(entries.iter().any(|e| {
        e.res_type == ResourceType::Array
            && e.name == "tabs"
            && e.value.as_deref() == Some("2 items")
    }));
    assert!(
        entries
            .iter()
            .any(|e| e.res_type == ResourceType::Id && e.name == "custom_view_id")
    );

    let layout_xml = r#"<LinearLayout xmlns:android="http://schemas.android.com/apk/res/android">
    <!-- <TextView android:id="@+id/commented_out" /> -->
    <TextView android:id="@+id/tv_title" android:text="@string/app_name" />
    <Button android:id="@+id/btn_launch" />
</LinearLayout>
"#;
    let ids = parse_layout_ids(
        "app/src/main/res/layout/activity_main.xml",
        "/work/app/src/main/res/layout/activity_main.xml",
        "",
        layout_xml,
    );
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0].name, "tv_title");
    assert_eq!(ids[0].span.line, 2);
    assert_eq!(ids[1].name, "btn_launch");
}

#[test]
fn extracts_code_and_xml_refs_skipping_comments_strings_and_android_framework() {
    let kt = r#"package com.demo
class MainActivity {
    // R.string.commented_out
    /* R.color.block_commented */
    val fake = "R.string.in_string"
    val ok = android.R.string.ok
    val title = getString(R.string.app_name)
    val accent = com.demo.R.color.brand_primary
}
"#;
    let refs = extract_code_resource_refs(kt, 0, 20);
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[0].res_type, ResourceType::String);
    assert_eq!(refs[0].name, "app_name");
    assert_eq!(refs[0].span.line, 6);
    assert_eq!(refs[1].res_type, ResourceType::Color);
    assert_eq!(refs[1].name, "brand_primary");
    assert_eq!(refs[1].span.line, 7);

    let xml = r#"<LinearLayout>
    <!-- @string/commented_out -->
    <TextView
        android:text="@string/app_name"
        android:textColor="@android:color/white"
        android:background="@color/brand_primary" />
</LinearLayout>
"#;
    let xml_refs = extract_xml_resource_refs(xml, 0, 20);
    assert_eq!(xml_refs.len(), 2);
    assert_eq!(xml_refs[0].res_type, ResourceType::String);
    assert_eq!(xml_refs[0].name, "app_name");
    assert_eq!(xml_refs[1].res_type, ResourceType::Color);
    assert_eq!(xml_refs[1].name, "brand_primary");
}

#[test]
fn detects_code_and_xml_completion_contexts_and_res_subpaths() {
    assert_eq!(
        parse_res_subpath("app/src/main/res/values-zh-rCN/strings.xml"),
        Some((
            "values".into(),
            "zh-rCN".into(),
            "strings.xml".into()
        ))
    );
    assert_eq!(
        parse_res_subpath("app/src/main/res/drawable/ic_logo.xml"),
        Some(("drawable".into(), String::new(), "ic_logo.xml".into()))
    );

    let kt_type = "val x = R.st";
    assert_eq!(
        find_code_resource_completion(kt_type, Position::new(0, 12)),
        Some(ResourceCompletionContext::CodeType {
            typed_prefix: "st".into(),
            replace_range: Range::new(Position::new(0, 10), Position::new(0, 12)),
        })
    );

    let kt_name = "val x = R.string.app_";
    assert_eq!(
        find_code_resource_completion(kt_name, Position::new(0, 21)),
        Some(ResourceCompletionContext::CodeName {
            res_type: ResourceType::String,
            typed_prefix: "app_".into(),
            replace_range: Range::new(Position::new(0, 17), Position::new(0, 21)),
        })
    );

    let xml_type = r#"android:text="@st"#;
    assert_eq!(
        find_xml_resource_completion(xml_type, Position::new(0, 17)),
        Some(ResourceCompletionContext::XmlType {
            typed_prefix: "st".into(),
            replace_range: Range::new(Position::new(0, 15), Position::new(0, 17)),
        })
    );

    let xml_name = r#"android:background="@color/pur"#;
    assert_eq!(
        find_xml_resource_completion(xml_name, Position::new(0, 30)),
        Some(ResourceCompletionContext::XmlName {
            res_type: ResourceType::Color,
            typed_prefix: "pur".into(),
            replace_range: Range::new(Position::new(0, 27), Position::new(0, 30)),
        })
    );
}

#[test]
fn parses_android_hex_colors_resolves_aliases_safely_and_formats_picker_presentations() {
    let hex6 = parse_android_hex_color("#4C8BF5").expect("hex6");
    assert_eq!(hex6.to_hex(), "#4C8BF5");
    let hex8 = parse_android_hex_color("#804C8BF5").expect("hex8");
    assert_eq!(hex8.to_hex(), "#804C8BF5");
    let compose = parse_android_hex_color("0xFF6200EE").expect("compose");
    assert_eq!(compose.to_hex(), "#6200EE");
    assert!(parse_android_hex_color("#12345").is_none());

    let mut idx = ResourceWorkspaceIndex::default();
    idx.overlay_xml_document(
        "/work/app/src/main/res/values/colors.xml",
        "app/src/main/res/values/colors.xml",
        r#"<resources>
    <color name="purple_500">#FF6200EE</color>
    <color name="brand_primary">@color/purple_500</color>
    <color name="cycle_a">@color/cycle_b</color>
    <color name="cycle_b">@color/cycle_a</color>
</resources>"#,
    );

    let (resolved, chain) = idx.resolve_color("brand_primary").expect("resolved alias");
    assert_eq!(resolved.to_hex(), "#6200EE");
    assert_eq!(chain, vec!["@color/purple_500", "#FF6200EE"]);
    assert!(idx.resolve_color("cycle_a").is_none());

    // Color extraction in XML skips XML character entities `&#123;` and catches hex + `@color/`
    let xml_colors = extract_color_infos(
        "/work/app/src/main/res/layout/activity_main.xml",
        r##"<View android:tag="&#123;" android:background="#FF6200EE" android:foreground="@color/brand_primary" />"##,
        Some(&idx),
    );
    assert_eq!(xml_colors.len(), 2);

    // Color extraction in Kotlin catches `R.color.*` and `Color(0xAARRGGBB)`
    let kt_colors = extract_color_infos(
        "/work/app/src/main/java/Theme.kt",
        "val a = R.color.brand_primary\nval b = Color(0xFF4C8BF5)\n",
        Some(&idx),
    );
    assert_eq!(kt_colors.len(), 2);

    // Color presentations preserve literal format and stay empty for symbolic references
    let sample = ColorInfo {
        range: Range::new(Position::new(0, 0), Position::new(0, 7)),
        red: 1.0,
        green: 0.0,
        blue: 0.5,
        alpha: 1.0,
    };
    assert_eq!(
        format_color_presentations("#4C8BF5", &sample),
        vec!["#FF0080", "#FFFF0080"]
    );
    assert_eq!(
        format_color_presentations("#FF4C8BF5", &sample),
        vec!["#FFFF0080"]
    );
    assert_eq!(
        format_color_presentations("0xFF4C8BF5", &sample),
        vec!["0xFFFF0080"]
    );
    assert!(format_color_presentations("@color/brand_primary", &sample).is_empty());
    assert!(format_color_presentations("R.color.brand_primary", &sample).is_empty());
}
