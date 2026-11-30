# Step 6.3 Technical Design — APK Analyzer Custom Editor

## 1. Architecture Overview

```text
plugin.toml
  engines.openidea = "^1.16"   // enables binary = true on customEditors (OpenIDEA v0.1.55 runs API 1.18)
  [[contributes.customEditors]]
    id = "android.apk-analyzer"
    title = "Android APK Analyzer"
    patterns = ["*.apk"]
    priority = "default"
    layout = "tab"
    web = "web/apk/index.html"
    binary = true

web/apk/
  ├── apk-parser.js   (universal UMD/window module: testable in Node.js AND browser)
  │   ├── readChunked(reader, offset, length)     // loops <= 1 MiB readRange calls
  │   ├── parseZipCentralDirectory(reader, size)  // EOCD + ZIP64 + Central Directory entries
  │   ├── detectApkSigningSchemes(reader, cdOffset, entries) // v1 META-INF + v2/v3 APK Sig Block 42
  │   ├── extractZipEntryBytes(reader, entry)     // local header skip + STORED / DecompressionStream("deflate-raw")
  │   ├── decodeAxml(uint8Array)                  // Android Binary XML -> { xmlText, manifestSummary }
  │   └── summarizeApk(entries, fileSize, sigs, manifest) // category breakdown + ABI breakdown + top files
  ├── index.html      (zero bundler, 4 tabs: Overview, Files, Manifest, Raw XML)
  ├── styles.css      (OpenIDEA --openidea-* theme tokens, dark/light adaptive, stacked size bar)
  └── app.js          (DOM-safe textContent-only UI + openidea.document.{size,readRange} + openidea.postMessage)

src/lib.rs
  ├── VIEW_APK_ANALYZER = "android.apk-analyzer"
  └── Views::handle(VIEW_APK_ANALYZER, ViewEvent::Message(raw), ctx)
      └── handles { type: "installApk" } -> extracts ctx.editor().path() -> cmd_install_apk(ctx, Some(&path))
          -> posts { type: "installResult", ok, message } via host::post_view_message(VIEW_APK_ANALYZER, ...)
```

## 2. Binary Formats & Edge Cases

### 2.1 ZIP Central Directory via `readRange`
- Read tail `min(fileSize, 65557)` bytes (max EOCD comment 65535 + 22 bytes).
- Scan backward for EOCD signature `0x06054b50` (`PK\x05\x06`).
- Extract `cdCount`, `cdSize`, `cdOffset` (if `0xFFFFFFFF`, also check ZIP64 EOCD locator `0x07064b50` & ZIP64 EOCD `0x06064b50`).
- Read Central Directory in chunks (`<= 1 MiB`) starting at `cdOffset`; iterate `PK\x01\x02` headers extracting `method`, `compSize`, `uncompSize`, `nameLen`, `extraLen`, `commentLen`, `localHeaderOffset`, and UTF-8 entry name.

### 2.2 APK Signing Block (v2 / v3) Detection
- If `cdOffset >= 32`:
  - Read 24 bytes at `cdOffset - 24`: last 16 bytes must equal ASCII `"APK Sig Block 42"`; preceding 8 bytes are `blockSize` (little-endian uint64).
  - If valid and `blockSize <= 8 MiB` and `cdOffset >= blockSize + 8`:
    - Scan ID-value pairs (`uint64 pairLen`, `uint32 id`, skip `pairLen - 4` bytes) inside the block:
      - `0x7109871a` → **APK Signature Scheme v2**
      - `0xf05368c0` → **APK Signature Scheme v3**
      - `0x1b93ad61` → **APK Signature Scheme v3.1**

### 2.3 Android Binary XML (`AXML`) Decoder
Chunk structure (all little-endian):
- Header: `type = 0x0003` (`RES_XML_TYPE`), `headerSize`, `chunkSize`.
- `0x0001` (`RES_STRING_POOL_TYPE`):
  - `stringCount`, `styleCount`, `flags` (bit 8 `0x100` = UTF-8 vs UTF-16LE), `stringsStart`.
  - UTF-8 entries: 1–2 byte charLen + 1–2 byte byteLen + UTF-8 bytes + `0x00`.
  - UTF-16LE entries: 2–4 byte charLen + UTF-16LE code units + `0x0000`.
- `0x0180` (`RES_XML_RESOURCE_MAP_TYPE`): array of `uint32` Android `android:*` resource IDs corresponding to string pool indices (helpful fallback when attribute name string is empty for stripped APKs, mapping key IDs like `0x0101021b`=`versionCode`, `0x0101021c`=`versionName`, `0x0101020c`=`minSdkVersion`, `0x01010270`=`targetSdkVersion`, `0x01010003`=`name`, `0x0101000f`=`debuggable`, `0x01010010`=`exported`).
- `0x0102` (`START_ELEMENT`): element name + `attrCount` × 20-byte attribute records (`ns`, `name`, `rawValue`, `typedValue { size, 0, dataType, data }`).
  - Format attribute values by `dataType`: `0x03` String, `0x01` `@0xHEX` Reference, `0x10` IntDec, `0x11` `0xHEX`, `0x12` Boolean (`data !== 0`), `0x04` Float, `0x05` Dimension, `0x1c..0x1f` `#AARRGGBB` Color.
- `0x0103` (`END_ELEMENT`): closes element and builds pretty-printed XML tree + structured manifest summary (`package`, `versionName`, `versionCode`, `minSdk`, `targetSdk`, `debuggable`, `permissions`, `activities`, `services`, `receivers`, `providers`, `launcherActivity`).
