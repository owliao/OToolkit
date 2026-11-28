use std::collections::HashMap;

use crate::models::BuildVariant;

/// Intermediate Gradle parse output for a single Android application module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedGradleModule {
    pub gradle_path: String,
    pub dir_rel: String,
    pub namespace: Option<String>,
    pub base_application_id: Option<String>,
    pub variants: Vec<BuildVariant>,
}

/// Strips `// ...` and `/* ... */` comments from Groovy / Kotlin DSL Gradle files in a single pass
/// while preserving single-quoted, double-quoted, and triple-quoted string literals (including
/// URLs like `https://...` and escaped quotes).
pub fn strip_gradle_comments(src: &str) -> String {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum State {
        Normal,
        LineComment,
        BlockComment,
        SingleQuote,
        DoubleQuote,
        TripleSingleQuote,
        TripleDoubleQuote,
    }

    let mut state = State::Normal;

    while i < len {
        let b = bytes[i];
        match state {
            State::Normal => {
                if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                    state = State::LineComment;
                    i += 2;
                    continue;
                }
                if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                    state = State::BlockComment;
                    out.push(' ');
                    i += 2;
                    continue;
                }
                if b == b'"' {
                    if i + 2 < len && bytes[i + 1] == b'"' && bytes[i + 2] == b'"' {
                        state = State::TripleDoubleQuote;
                        out.push_str("\"\"\"");
                        i += 3;
                        continue;
                    }
                    state = State::DoubleQuote;
                    out.push('"');
                    i += 1;
                    continue;
                }
                if b == b'\'' {
                    if i + 2 < len && bytes[i + 1] == b'\'' && bytes[i + 2] == b'\'' {
                        state = State::TripleSingleQuote;
                        out.push_str("'''");
                        i += 3;
                        continue;
                    }
                    state = State::SingleQuote;
                    out.push('\'');
                    i += 1;
                    continue;
                }
                let ch = src[i..].chars().next().unwrap_or('\0');
                out.push(ch);
                i += ch.len_utf8();
            }
            State::LineComment => {
                if b == b'\n' {
                    out.push('\n');
                    state = State::Normal;
                }
                i += 1;
            }
            State::BlockComment => {
                if b == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                    state = State::Normal;
                    i += 2;
                    continue;
                }
                if b == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            State::SingleQuote => {
                if b == b'\\' && i + 1 < len {
                    let next = src[i + 1..].chars().next().unwrap_or('\0');
                    out.push('\\');
                    out.push(next);
                    i += 1 + next.len_utf8();
                    continue;
                }
                if b == b'\'' {
                    state = State::Normal;
                    out.push('\'');
                    i += 1;
                    continue;
                }
                let ch = src[i..].chars().next().unwrap_or('\0');
                out.push(ch);
                i += ch.len_utf8();
            }
            State::DoubleQuote => {
                if b == b'\\' && i + 1 < len {
                    let next = src[i + 1..].chars().next().unwrap_or('\0');
                    out.push('\\');
                    out.push(next);
                    i += 1 + next.len_utf8();
                    continue;
                }
                if b == b'"' {
                    state = State::Normal;
                    out.push('"');
                    i += 1;
                    continue;
                }
                let ch = src[i..].chars().next().unwrap_or('\0');
                out.push(ch);
                i += ch.len_utf8();
            }
            State::TripleSingleQuote => {
                if b == b'\'' && i + 2 < len && bytes[i + 1] == b'\'' && bytes[i + 2] == b'\'' {
                    state = State::Normal;
                    out.push_str("'''");
                    i += 3;
                    continue;
                }
                let ch = src[i..].chars().next().unwrap_or('\0');
                out.push(ch);
                i += ch.len_utf8();
            }
            State::TripleDoubleQuote => {
                if b == b'"' && i + 2 < len && bytes[i + 1] == b'"' && bytes[i + 2] == b'"' {
                    state = State::Normal;
                    out.push_str("\"\"\"");
                    i += 3;
                    continue;
                }
                let ch = src[i..].chars().next().unwrap_or('\0');
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    out
}

/// Parses `settings.gradle` or `settings.gradle.kts` and returns ordered `(gradle_path, dir_rel)`
/// pairs with `/`-normalized relative paths.
pub fn parse_settings_gradle(src: &str) -> Vec<(String, String)> {
    let clean = strip_gradle_comments(src);
    let mut modules: Vec<String> = Vec::new();
    let mut dir_overrides: HashMap<String, String> = HashMap::new();

    // Pass 1: collect all `include(...)` and Groovy `include ':app', ...` statements.
    let bytes = clean.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if let Some(after_quote) = skip_string_literal(&clean, i) {
            i = after_quote;
            continue;
        }
        if matches_keyword_at(&clean, i, "include") {
            let after_kw = skip_horizontal_ws(&clean, i + "include".len());
            if after_kw < bytes.len() && bytes[after_kw] == b'(' {
                if let Some((inner, end_pos)) = extract_paren_group(&clean, after_kw) {
                    for lit in extract_string_literals(inner) {
                        if let Some(norm) = normalize_gradle_module_path(&lit)
                            && !modules.contains(&norm)
                        {
                            modules.push(norm);
                        }
                    }
                    i = end_pos;
                    continue;
                }
            } else if after_kw < bytes.len() && (bytes[after_kw] == b'\'' || bytes[after_kw] == b'"')
            {
                let (stmt, end_pos) = read_groovy_include_args(&clean, after_kw);
                for lit in extract_string_literals(stmt) {
                    if let Some(norm) = normalize_gradle_module_path(&lit)
                        && !modules.contains(&norm)
                    {
                        modules.push(norm);
                    }
                }
                i = end_pos;
                continue;
            }
        }

        // Pass 2 (inline): `project(":xxx").projectDir = file("custom/path")`
        if matches_keyword_at(&clean, i, "project") {
            let after_kw = skip_ws(&clean, i + "project".len());
            if after_kw < bytes.len()
                && bytes[after_kw] == b'('
                && let Some((proj_inner, after_proj_paren)) = extract_paren_group(&clean, after_kw)
                && let Some(mod_lit) = extract_string_literals(proj_inner).into_iter().next()
                && let Some(mod_path) = normalize_gradle_module_path(&mod_lit)
            {
                let after_dot = skip_ws(&clean, after_proj_paren);
                if clean[after_dot..].starts_with('.') {
                    let after_field = skip_ws(&clean, after_dot + 1);
                    if clean[after_field..].starts_with("projectDir") {
                        let after_pd = skip_ws(&clean, after_field + "projectDir".len());
                        if after_pd < bytes.len() && bytes[after_pd] == b'=' {
                            let rhs_start = skip_ws(&clean, after_pd + 1);
                            let rhs_end = find_statement_end(&clean, rhs_start);
                            let rhs = &clean[rhs_start..rhs_end];
                            if let Some(custom_dir) = extract_project_dir_from_rhs(rhs) {
                                dir_overrides.insert(mod_path, normalize_rel_path(&custom_dir));
                                i = rhs_end;
                                continue;
                            }
                        }
                    }
                }
            }
        }

        i += 1;
    }

    modules
        .into_iter()
        .map(|gradle_path| {
            let dir_rel = dir_overrides
                .remove(&gradle_path)
                .unwrap_or_else(|| default_module_dir_rel(&gradle_path));
            (gradle_path, dir_rel)
        })
        .collect()
}

/// Resolves modules from optional `settings.gradle(.kts)` content, falling back to `(":app", "app")`
/// when settings yields no modules and `app/build.gradle(.kts)` exists.
pub fn resolve_settings_modules(
    settings_content: Option<&str>,
    has_app_build_gradle: bool,
) -> Vec<(String, String)> {
    let parsed = settings_content
        .map(parse_settings_gradle)
        .unwrap_or_default();
    if parsed.is_empty() && has_app_build_gradle {
        vec![(":app".to_owned(), "app".to_owned())]
    } else {
        parsed
    }
}

#[derive(Debug, Clone)]
struct BuildTypeSpec {
    name: String,
    application_id: Option<String>,
    application_id_suffix: Option<String>,
}

#[derive(Debug, Clone)]
struct ProductFlavorSpec {
    name: String,
    dimension: Option<String>,
    application_id: Option<String>,
    application_id_suffix: Option<String>,
}

/// Parses an Android module's `build.gradle` or `build.gradle.kts` without using `regex`.
///
/// Returns `None` for non-application modules (e.g., `com.android.library` or pure JVM modules).
pub fn parse_build_gradle(
    gradle_path: &str,
    dir_rel: &str,
    src: &str,
) -> Option<ParsedGradleModule> {
    let clean = strip_gradle_comments(src);
    let android_body = find_named_block(&clean, "android");

    let is_app_plugin = clean.contains("com.android.application")
        || clean.contains("libs.plugins.android.application")
        || clean.contains("libs.plugins.androidApplication");
    let has_android_and_app_id = android_body.is_some()
        && clean.contains("applicationId")
        && !clean.contains("com.android.library");

    if !is_app_plugin && !has_android_and_app_id {
        return None;
    }

    let mut namespace = None;
    let mut default_application_id = None;
    let mut flavor_dimensions: Vec<String> = Vec::new();
    let mut build_types: Vec<BuildTypeSpec> = Vec::new();
    let mut product_flavors: Vec<ProductFlavorSpec> = Vec::new();

    if let Some(android) = android_body {
        namespace = extract_top_level_string_prop(android, "namespace");
        flavor_dimensions = extract_flavor_dimensions(android);

        if let Some(default_cfg) = find_named_block(android, "defaultConfig") {
            default_application_id = extract_top_level_string_prop(default_cfg, "applicationId");
        }

        if let Some(bt_body) = find_named_block(android, "buildTypes") {
            for (bt_name, bt_block) in extract_child_blocks(bt_body) {
                let spec = BuildTypeSpec {
                    name: bt_name,
                    application_id: extract_top_level_string_prop(bt_block, "applicationId"),
                    application_id_suffix: extract_top_level_string_prop(
                        bt_block,
                        "applicationIdSuffix",
                    ),
                };
                upsert_build_type(&mut build_types, spec);
            }
        }

        if let Some(pf_body) = find_named_block(android, "productFlavors") {
            for (fl_name, fl_block) in extract_child_blocks(pf_body) {
                let spec = ProductFlavorSpec {
                    name: fl_name,
                    dimension: extract_top_level_string_prop(fl_block, "dimension"),
                    application_id: extract_top_level_string_prop(fl_block, "applicationId"),
                    application_id_suffix: extract_top_level_string_prop(
                        fl_block,
                        "applicationIdSuffix",
                    ),
                };
                product_flavors.push(spec);
            }
        }
    }

    ensure_default_build_types(&mut build_types);

    let base_app_id = default_application_id.clone().or_else(|| namespace.clone());
    let variants = build_variants(
        gradle_path,
        base_app_id.as_deref(),
        &flavor_dimensions,
        &product_flavors,
        &build_types,
    );

    Some(ParsedGradleModule {
        gradle_path: gradle_path.to_owned(),
        dir_rel: normalize_rel_path(dir_rel),
        namespace,
        base_application_id: default_application_id,
        variants,
    })
}

fn upsert_build_type(list: &mut Vec<BuildTypeSpec>, incoming: BuildTypeSpec) {
    if let Some(existing) = list.iter_mut().find(|b| b.name == incoming.name) {
        if incoming.application_id.is_some() {
            existing.application_id = incoming.application_id;
        }
        if incoming.application_id_suffix.is_some() {
            existing.application_id_suffix = incoming.application_id_suffix;
        }
    } else {
        list.push(incoming);
    }
}

fn ensure_default_build_types(list: &mut Vec<BuildTypeSpec>) {
    if !list.iter().any(|b| b.name == "debug") {
        list.insert(
            0,
            BuildTypeSpec {
                name: "debug".to_owned(),
                application_id: None,
                application_id_suffix: None,
            },
        );
    }
    if !list.iter().any(|b| b.name == "release") {
        let insert_pos = list
            .iter()
            .position(|b| b.name == "debug")
            .map(|p| p + 1)
            .unwrap_or(list.len());
        list.insert(
            insert_pos,
            BuildTypeSpec {
                name: "release".to_owned(),
                application_id: None,
                application_id_suffix: None,
            },
        );
    }
}

fn build_variants(
    gradle_path: &str,
    base_app_id: Option<&str>,
    declared_dimensions: &[String],
    flavors: &[ProductFlavorSpec],
    build_types: &[BuildTypeSpec],
) -> Vec<BuildVariant> {
    if flavors.is_empty() {
        return build_types
            .iter()
            .map(|bt| {
                let app_id = compute_application_id(base_app_id, &[], bt);
                BuildVariant {
                    name: bt.name.clone(),
                    flavors: Vec::new(),
                    build_type: bt.name.clone(),
                    application_id: app_id,
                    assemble_task: format!("{gradle_path}:assemble{}", capitalize(&bt.name)),
                }
            })
            .collect();
    }

    // Build ordered dimension buckets.
    let mut dims: Vec<String> = declared_dimensions.to_vec();
    for fl in flavors {
        if let Some(dim) = &fl.dimension
            && !dims.contains(dim)
        {
            dims.push(dim.clone());
        }
    }
    if dims.is_empty() {
        dims.push("default".to_owned());
    }

    let mut buckets: Vec<Vec<&ProductFlavorSpec>> = vec![Vec::new(); dims.len()];
    for fl in flavors {
        let idx = fl
            .dimension
            .as_deref()
            .and_then(|d| dims.iter().position(|x| x == d))
            .unwrap_or(0);
        buckets[idx].push(fl);
    }
    let non_empty_buckets: Vec<Vec<&ProductFlavorSpec>> =
        buckets.into_iter().filter(|b| !b.is_empty()).collect();

    // Cartesian product across dimensions.
    let mut combos: Vec<Vec<&ProductFlavorSpec>> = vec![Vec::new()];
    for bucket in &non_empty_buckets {
        let mut next = Vec::with_capacity(combos.len() * bucket.len());
        for prefix in &combos {
            for fl in bucket {
                let mut row = prefix.clone();
                row.push(fl);
                next.push(row);
            }
        }
        combos = next;
    }

    let mut variants = Vec::with_capacity(combos.len() * build_types.len());
    for combo in &combos {
        for bt in build_types {
            let mut segments: Vec<&str> = combo.iter().map(|f| f.name.as_str()).collect();
            segments.push(bt.name.as_str());
            let name = to_lower_camel(&segments);
            let assemble_task = format!("{gradle_path}:assemble{}", to_upper_camel(&segments));
            let application_id = compute_application_id(base_app_id, combo, bt);

            variants.push(BuildVariant {
                name,
                flavors: combo.iter().map(|f| f.name.clone()).collect(),
                build_type: bt.name.clone(),
                application_id,
                assemble_task,
            });
        }
    }
    variants
}

fn compute_application_id(
    base_app_id: Option<&str>,
    flavors: &[&ProductFlavorSpec],
    bt: &BuildTypeSpec,
) -> Option<String> {
    let mut effective_base: Option<&str> = base_app_id;
    for fl in flavors {
        if let Some(id) = fl.application_id.as_deref() {
            effective_base = Some(id);
        }
    }
    if let Some(id) = bt.application_id.as_deref() {
        effective_base = Some(id);
    }

    let mut result = effective_base?.to_owned();
    for fl in flavors {
        if let Some(suffix) = fl.application_id_suffix.as_deref() {
            result.push_str(suffix);
        }
    }
    if let Some(suffix) = bt.application_id_suffix.as_deref() {
        result.push_str(suffix);
    }
    Some(result)
}

fn extract_flavor_dimensions(android_body: &str) -> Vec<String> {
    let bytes = android_body.as_bytes();
    let mut dims = Vec::new();
    let mut depth = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        if let Some(next) = skip_string_literal(android_body, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'{' => {
                depth += 1;
                i += 1;
                continue;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                i += 1;
                continue;
            }
            _ => {}
        }

        if depth == 0 && matches_keyword_at(android_body, i, "flavorDimensions") {
            let start = i + "flavorDimensions".len();
            let end = find_statement_end(android_body, start);
            for lit in extract_string_literals(&android_body[start..end]) {
                if !lit.is_empty() && !dims.contains(&lit) {
                    dims.push(lit);
                }
            }
            i = end;
            continue;
        }

        i += 1;
    }

    dims
}

/// Extracts a string property (`key = "val"`, `key "val"`, `key 'val'`) at brace depth 0.
fn extract_top_level_string_prop(block_body: &str, key: &str) -> Option<String> {
    let bytes = block_body.as_bytes();
    let mut depth = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        if let Some(next) = skip_string_literal(block_body, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'{' => {
                depth += 1;
                i += 1;
                continue;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                i += 1;
                continue;
            }
            _ => {}
        }

        if depth == 0 && matches_keyword_at(block_body, i, key) {
            let mut cursor = skip_horizontal_ws(block_body, i + key.len());
            if cursor < bytes.len() && bytes[cursor] == b'=' {
                cursor = skip_horizontal_ws(block_body, cursor + 1);
            }
            if cursor < bytes.len()
                && (bytes[cursor] == b'"' || bytes[cursor] == b'\'')
                && let Some((val, _)) = parse_string_literal(block_body, cursor)
            {
                return Some(val);
            }
        }

        i += 1;
    }

    None
}

/// Finds the first top-level (depth 0) `<name> { ... }` block and returns its inner body slice.
fn find_named_block<'a>(src: &'a str, name: &str) -> Option<&'a str> {
    let bytes = src.as_bytes();
    let mut depth = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        if let Some(next) = skip_string_literal(src, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'{' => {
                depth += 1;
                i += 1;
                continue;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                i += 1;
                continue;
            }
            _ => {}
        }

        if depth == 0 && matches_keyword_at(src, i, name) {
            let after_kw = skip_ws(src, i + name.len());
            if after_kw < bytes.len() && bytes[after_kw] == b'{' {
                let (inner, _) = extract_brace_group(src, after_kw)?;
                return Some(inner);
            }
        }

        i += 1;
    }

    None
}

/// Extracts direct child blocks inside `buildTypes { ... }` or `productFlavors { ... }`.
///
/// Supports both Groovy (`debug { ... }`) and Kotlin DSL (`getByName("debug") { ... }`,
/// `named("debug") { ... }`, `create("staging") { ... }`, `maybeCreate(...)`, `register(...)`).
fn extract_child_blocks(block_body: &str) -> Vec<(String, &str)> {
    let bytes = block_body.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut header_start = 0usize;

    while i < bytes.len() {
        if let Some(next) = skip_string_literal(block_body, i) {
            i = next;
            continue;
        }
        if bytes[i] == b'{' {
            let header = &block_body[header_start..i];
            if let Some((inner, end_pos)) = extract_brace_group(block_body, i) {
                if let Some(name) = parse_child_block_name(header) {
                    out.push((name, inner));
                }
                i = end_pos;
                header_start = end_pos;
                continue;
            }
        } else if bytes[i] == b'\n' || bytes[i] == b';' {
            // Keep header tight to the current statement when not inside parens.
            if !has_unclosed_paren(&block_body[header_start..i]) {
                header_start = i + 1;
            }
        }
        i += 1;
    }

    out
}

fn parse_child_block_name(header: &str) -> Option<String> {
    let trimmed = header.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Kotlin DSL factory forms: getByName("debug"), named("release"), create("free"), register("pro"), maybeCreate("qa")
    for fn_name in ["getByName", "maybeCreate", "create", "named", "register"] {
        if let Some(pos) = trimmed.rfind(fn_name) {
            let after = skip_ws(trimmed, pos + fn_name.len());
            if trimmed.as_bytes().get(after) == Some(&b'(')
                && let Some((inner, _)) = extract_paren_group(trimmed, after)
                && let Some(lit) = extract_string_literals(inner).into_iter().next()
                && !lit.is_empty()
            {
                return Some(lit);
            }
        }
    }

    // Groovy DSL direct identifier: `debug`, `release`, `free`, `staging`
    let ident = trimmed
        .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .find(|s| !s.is_empty())?;
    if matches!(
        ident,
        "if" | "else" | "for" | "while" | "when" | "try" | "catch" | "all" | "configureEach"
    ) {
        return None;
    }
    Some(ident.to_owned())
}

fn has_unclosed_paren(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut i = 0usize;
    while i < bytes.len() {
        if let Some(next) = skip_string_literal(s, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    depth > 0
}

fn extract_brace_group(src: &str, open_idx: usize) -> Option<(&str, usize)> {
    let bytes = src.as_bytes();
    if bytes.get(open_idx) != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open_idx;
    while i < bytes.len() {
        if let Some(next) = skip_string_literal(src, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&src[open_idx + 1..i], i + 1));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn extract_paren_group(src: &str, open_idx: usize) -> Option<(&str, usize)> {
    let bytes = src.as_bytes();
    if bytes.get(open_idx) != Some(&b'(') {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open_idx;
    while i < bytes.len() {
        if let Some(next) = skip_string_literal(src, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&src[open_idx + 1..i], i + 1));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn read_groovy_include_args(src: &str, start: usize) -> (&str, usize) {
    let bytes = src.as_bytes();
    let mut i = start;
    let mut last_non_ws = b'\0';

    while i < bytes.len() {
        if let Some(next) = skip_string_literal(src, i) {
            last_non_ws = bytes[next - 1];
            i = next;
            continue;
        }
        let b = bytes[i];
        if b == b';' {
            return (&src[start..i], i + 1);
        }
        if b == b'\n' {
            if last_non_ws != b',' {
                return (&src[start..i], i + 1);
            }
            i += 1;
            continue;
        }
        if !b.is_ascii_whitespace() {
            last_non_ws = b;
        }
        i += 1;
    }
    (&src[start..], bytes.len())
}

fn find_statement_end(src: &str, start: usize) -> usize {
    let bytes = src.as_bytes();
    let mut i = start;
    let mut paren_depth = 0usize;

    while i < bytes.len() {
        if let Some(next) = skip_string_literal(src, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b';' | b'\n' if paren_depth == 0 => return i,
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

fn extract_project_dir_from_rhs(rhs: &str) -> Option<String> {
    let lower = rhs.to_ascii_lowercase();
    if let Some(pos) = lower.find("file") {
        let after = skip_ws(rhs, pos + 4);
        if rhs.as_bytes().get(after) == Some(&b'(')
            && let Some((inner, _)) = extract_paren_group(rhs, after)
        {
            return extract_string_literals(inner).into_iter().last();
        }
    }
    extract_string_literals(rhs).into_iter().last()
}

fn extract_string_literals(src: &str) -> Vec<String> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if (bytes[i] == b'"' || bytes[i] == b'\'')
            && let Some((val, next)) = parse_string_literal(src, i)
        {
            out.push(val);
            i = next;
            continue;
        }
        i += 1;
    }
    out
}

fn skip_string_literal(src: &str, idx: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let b = *bytes.get(idx)?;
    if b != b'"' && b != b'\'' {
        return None;
    }
    parse_string_literal(src, idx).map(|(_, next)| next)
}

fn parse_string_literal(src: &str, idx: usize) -> Option<(String, usize)> {
    let bytes = src.as_bytes();
    let quote = *bytes.get(idx)?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }

    // Triple-quoted string
    if idx + 2 < bytes.len() && bytes[idx + 1] == quote && bytes[idx + 2] == quote {
        let mut i = idx + 3;
        while i + 2 < bytes.len() {
            if bytes[i] == quote && bytes[i + 1] == quote && bytes[i + 2] == quote {
                return Some((src[idx + 3..i].to_owned(), i + 3));
            }
            i += 1;
        }
        return Some((src[idx + 3..].to_owned(), bytes.len()));
    }

    let mut out = String::new();
    let mut i = idx + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            let next_ch = src[i + 1..].chars().next().unwrap_or('\0');
            out.push(next_ch);
            i += 1 + next_ch.len_utf8();
            continue;
        }
        if bytes[i] == quote {
            return Some((out, i + 1));
        }
        let ch = src[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    None
}

fn matches_keyword_at(src: &str, idx: usize, kw: &str) -> bool {
    if !src[idx..].starts_with(kw) {
        return false;
    }
    if idx > 0 {
        let prev = src.as_bytes()[idx - 1];
        if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'.' {
            return false;
        }
    }
    let after = idx + kw.len();
    if after < src.len() {
        let next = src.as_bytes()[after];
        if next.is_ascii_alphanumeric() || next == b'_' {
            return false;
        }
    }
    true
}

fn skip_ws(src: &str, mut idx: usize) -> usize {
    let bytes = src.as_bytes();
    while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
        idx += 1;
    }
    idx
}

fn skip_horizontal_ws(src: &str, mut idx: usize) -> usize {
    let bytes = src.as_bytes();
    while idx < bytes.len() && matches!(bytes[idx], b' ' | b'\t' | b'\r') {
        idx += 1;
    }
    idx
}

fn normalize_gradle_module_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == ":" {
        return None;
    }
    if trimmed.starts_with(':') {
        Some(trimmed.to_owned())
    } else {
        Some(format!(":{trimmed}"))
    }
}

fn default_module_dir_rel(gradle_path: &str) -> String {
    gradle_path.trim_start_matches(':').replace(':', "/")
}

fn normalize_rel_path(path: &str) -> String {
    let replaced = path.trim().replace('\\', "/");
    let stripped = replaced.trim_start_matches("./").trim_end_matches('/');
    stripped.to_owned()
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => {
            let mut out = String::with_capacity(s.len());
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
            out
        }
    }
}

fn to_upper_camel(segments: &[&str]) -> String {
    let mut out = String::new();
    for seg in segments {
        out.push_str(&capitalize(seg));
    }
    out
}

fn to_lower_camel(segments: &[&str]) -> String {
    let mut out = String::new();
    for (idx, seg) in segments.iter().enumerate() {
        if idx == 0 {
            let mut chars = seg.chars();
            if let Some(first) = chars.next() {
                out.extend(first.to_lowercase());
                out.push_str(chars.as_str());
            }
        } else {
            out.push_str(&capitalize(seg));
        }
    }
    out
}
