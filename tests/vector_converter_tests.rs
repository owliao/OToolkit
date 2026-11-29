use openidea_android_otoolkit::tools::vector::{
    VectorError, parse_android_color, parse_svg, parse_svg_color, parse_vector_drawable,
    sanitize_android_drawable_name, vector_to_android_xml, vector_to_svg,
};

#[test]
fn parses_android_vector_with_argb_groups_clip_trim_and_gradient() {
    let xml = r##"
    <vector xmlns:android="http://schemas.android.com/apk/res/android"
        xmlns:aapt="http://schemas.android.com/aapt"
        android:width="24dp"
        android:height="24dp"
        android:viewportWidth="24"
        android:viewportHeight="24"
        android:tint="?attr/colorControlNormal">
        <group
            android:name="icon_group"
            android:pivotX="12"
            android:pivotY="12"
            android:rotation="45"
            android:scaleX="0.8"
            android:scaleY="0.8"
            android:translateX="1"
            android:translateY="-2">
            <clip-path android:pathData="M0,0h24v24h-24z" />
            <path
                android:name="badge"
                android:pathData="M12,2L22,12L12,22L2,12Z"
                android:fillColor="#80FF5722"
                android:fillType="evenOdd"
                android:strokeColor="#FF00AA"
                android:strokeWidth="1.5"
                android:strokeLineCap="round"
                android:trimPathStart="0.1"
                android:trimPathEnd="0.9" />
            <path android:pathData="M4,4h16v16h-16z">
                <aapt:attr name="android:fillColor">
                    <gradient
                        android:type="linear"
                        android:startX="0"
                        android:startY="0"
                        android:endX="24"
                        android:endY="24">
                        <item android:offset="0" android:color="#FF2196F3" />
                        <item android:offset="1" android:color="#8000BCD4" />
                    </gradient>
                </aapt:attr>
            </path>
        </group>
    </vector>
    "##;

    let doc = parse_vector_drawable(xml).expect("parse vector");
    assert_eq!(doc.width, 24.0);
    assert_eq!(doc.height, 24.0);
    assert_eq!(doc.viewport_width, 24.0);
    assert!(doc.warnings.iter().any(|w| w.contains("?attr/colorControlNormal")));

    let svg = vector_to_svg(&doc);
    assert!(svg.contains("viewBox=\"0 0 24 24\""));
    assert!(svg.contains("<clipPath id=\"clip_1\">"));
    assert!(svg.contains("<linearGradient id=\"grad_2\""));
    assert!(svg.contains("fill=\"#FF5722\""));
    assert!(svg.contains("fill-opacity=\"0.502\""));
    assert!(svg.contains("fill-rule=\"evenodd\""));
    assert!(svg.contains("pathLength=\"1\" stroke-dasharray=\"0.8 0.2\""));
    assert!(svg.contains("transform=\"translate(1 -2) translate(12 12) rotate(45) scale(0.8 0.8) translate(-12 -12)\""));
}

#[test]
fn converts_svg_primitives_transforms_and_gradients_to_android_vector() {
    let svg = r##"
    <svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="2 4 24 24">
        <defs>
            <linearGradient id="g1" x1="0" y1="0" x2="24" y2="24">
                <stop offset="0%" stop-color="#3b82f6" />
                <stop offset="100%" stop-color="rgba(16, 185, 129, 0.5)" />
            </linearGradient>
        </defs>
        <g transform="translate(2, 3) rotate(15 12 12)">
            <rect x="2" y="2" width="20" height="20" rx="4" fill="url(#g1)" />
            <circle cx="12" cy="12" r="5" style="fill: white; stroke: #112233; stroke-width: 2" />
            <line x1="0" y1="0" x2="24" y2="24" stroke="red" stroke-width="1.5" stroke-linecap="round" />
            <polygon points="12,2 22,20 2,20" fill="#ff0" fill-rule="evenodd" />
        </g>
        <text x="0" y="10">Ignored</text>
    </svg>
    "##;

    let doc = parse_svg(svg).expect("parse svg");
    assert_eq!(doc.width, 32.0);
    assert_eq!(doc.height, 32.0);
    assert_eq!(doc.viewport_width, 24.0);
    assert_eq!(doc.viewport_height, 24.0);
    assert!(doc.warnings.iter().any(|w| w.contains("<text>")));

    let android_xml = vector_to_android_xml(&doc);
    assert!(android_xml.contains("xmlns:aapt=\"http://schemas.android.com/aapt\""));
    assert!(android_xml.contains("android:translateX=\"-2\""));
    assert!(android_xml.contains("android:translateY=\"-4\""));
    assert!(android_xml.contains("android:rotation=\"15\""));
    assert!(android_xml.contains("android:pivotX=\"12\""));
    assert!(android_xml.contains("android:fillColor=\"#FFFFFF\""));
    assert!(android_xml.contains("android:strokeColor=\"#FF0000\""));
    assert!(android_xml.contains("android:fillType=\"evenOdd\""));
    assert!(android_xml.contains("<aapt:attr name=\"android:fillColor\">"));
    assert!(android_xml.contains("#8010B981"));

    // Round-trip: generated Android XML must parse cleanly back!
    let reparsed = parse_vector_drawable(&android_xml).expect("round-trip parse");
    assert_eq!(reparsed.viewport_width, 24.0);
    assert_eq!(reparsed.viewport_height, 24.0);
}

#[test]
fn non_vector_xml_returns_clean_typed_error() {
    let shape = r##"<shape xmlns:android="http://schemas.android.com/apk/res/android"><solid android:color="#fff"/></shape>"##;
    let err = parse_vector_drawable(shape).expect_err("shape is not vector");
    assert_eq!(
        err,
        VectorError::NotVectorDrawable {
            root_tag: "shape".into()
        }
    );
}

#[test]
fn color_parsers_and_drawable_name_sanitizer_handle_edge_cases() {
    let argb = parse_android_color("#80112233");
    assert_eq!(argb.hex_rgb, "#112233");
    assert!((argb.alpha - (128.0 / 255.0)).abs() < 0.001);

    let short_argb = parse_android_color("#8F0A");
    assert_eq!(short_argb.hex_rgb, "#FF00AA");
    assert!((short_argb.alpha - (0x88 as f64 / 255.0)).abs() < 0.001);

    let css_rgba = parse_svg_color("#11223380");
    assert_eq!(css_rgba.hex_rgb, "#112233");
    assert!((css_rgba.alpha - (128.0 / 255.0)).abs() < 0.001);

    assert_eq!(sanitize_android_drawable_name("My-Icon (2)"), "my_icon_2");
    assert_eq!(sanitize_android_drawable_name("24px-arrow"), "ic_24px_arrow");
    assert_eq!(sanitize_android_drawable_name("___"), "ic_vector");
}
