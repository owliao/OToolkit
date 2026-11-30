import assert from "node:assert/strict";
import zlib from "node:zlib";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const ApkParser = require("../web/apk/apk-parser.js");

function u16le(n) {
  const b = Buffer.alloc(2);
  b.writeUInt16LE(n, 0);
  return b;
}

function u32le(n) {
  const b = Buffer.alloc(4);
  b.writeUInt32LE(n >>> 0, 0);
  return b;
}

function u64le(n) {
  const b = Buffer.alloc(8);
  b.writeBigUInt64LE(BigInt(n), 0);
  return b;
}

/** Builds a valid Android Binary XML (AXML) buffer for AndroidManifest.xml. */
function buildSyntheticAxml() {
  const strings = [
    "android", // 0
    "http://schemas.android.com/apk/res/android", // 1
    "manifest", // 2
    "package", // 3
    "com.owliao.shop", // 4
    "versionCode", // 5
    "versionName", // 6
    "2.4.0", // 7
    "uses-sdk", // 8
    "minSdkVersion", // 9
    "targetSdkVersion", // 10
    "uses-permission", // 11
    "name", // 12
    "android.permission.INTERNET", // 13
    "application", // 14
    "debuggable", // 15
    "activity", // 16
    ".MainActivity", // 17
    "exported", // 18
    "intent-filter", // 19
    "action", // 20
    "android.intent.action.MAIN", // 21
    "category", // 22
    "android.intent.category.LAUNCHER", // 23
  ];

  // UTF-8 StringPool chunk
  const encodedStrings = [];
  const offsets = [];
  let cursor = 0;
  for (const s of strings) {
    offsets.push(cursor);
    const utf8 = Buffer.from(s, "utf8");
    const entry = Buffer.concat([Buffer.from([s.length, utf8.length]), utf8, Buffer.from([0])]);
    encodedStrings.push(entry);
    cursor += entry.length;
  }
  const stringDataRaw = Buffer.concat(encodedStrings);
  const padLen = (4 - (stringDataRaw.length % 4)) % 4;
  const stringData = Buffer.concat([stringDataRaw, Buffer.alloc(padLen)]);
  const stringsStart = 28 + strings.length * 4;
  const poolSize = stringsStart + stringData.length;
  const stringPoolChunk = Buffer.concat([
    u16le(0x0001),
    u16le(28),
    u32le(poolSize),
    u32le(strings.length),
    u32le(0), // styleCount
    u32le(0x00000100), // UTF-8 flag
    u32le(stringsStart),
    u32le(0),
    ...offsets.map(u32le),
    stringData,
  ]);

  const startNs = Buffer.concat([
    u16le(0x0100),
    u16le(16),
    u32le(24),
    u32le(1),
    u32le(0xffffffff),
    u32le(0), // "android"
    u32le(1), // uri
  ]);

  function startEl(nameIdx, attrs) {
    const attrBufs = attrs.map(({ ns, name, rawVal, dataType, data }) =>
      Buffer.concat([
        u32le(ns),
        u32le(name),
        u32le(rawVal),
        u16le(8),
        Buffer.from([0, dataType]),
        u32le(data),
      ]),
    );
    const chunkSize = 36 + attrBufs.length * 20;
    return Buffer.concat([
      u16le(0x0102),
      u16le(16),
      u32le(chunkSize),
      u32le(1),
      u32le(0xffffffff),
      u32le(0xffffffff), // ns
      u32le(nameIdx),
      u16le(20), // attrStart
      u16le(20), // attrSize
      u16le(attrs.length),
      u16le(0),
      u16le(0),
      u16le(0),
      ...attrBufs,
    ]);
  }

  function endEl(nameIdx) {
    return Buffer.concat([
      u16le(0x0103),
      u16le(16),
      u32le(24),
      u32le(1),
      u32le(0xffffffff),
      u32le(0xffffffff),
      u32le(nameIdx),
    ]);
  }

  const body = Buffer.concat([
    stringPoolChunk,
    startNs,
    startEl(2, [
      { ns: 0xffffffff, name: 3, rawVal: 4, dataType: 0x03, data: 4 },
      { ns: 1, name: 5, rawVal: 0xffffffff, dataType: 0x10, data: 42 },
      { ns: 1, name: 6, rawVal: 7, dataType: 0x03, data: 7 },
    ]),
    startEl(8, [
      { ns: 1, name: 9, rawVal: 0xffffffff, dataType: 0x10, data: 24 },
      { ns: 1, name: 10, rawVal: 0xffffffff, dataType: 0x10, data: 35 },
    ]),
    endEl(8),
    startEl(11, [{ ns: 1, name: 12, rawVal: 13, dataType: 0x03, data: 13 }]),
    endEl(11),
    startEl(14, [{ ns: 1, name: 15, rawVal: 0xffffffff, dataType: 0x12, data: 1 }]),
    startEl(16, [
      { ns: 1, name: 12, rawVal: 17, dataType: 0x03, data: 17 },
      { ns: 1, name: 18, rawVal: 0xffffffff, dataType: 0x12, data: 1 },
    ]),
    startEl(19, []),
    startEl(20, [{ ns: 1, name: 12, rawVal: 21, dataType: 0x03, data: 21 }]),
    endEl(20),
    startEl(22, [{ ns: 1, name: 12, rawVal: 23, dataType: 0x03, data: 23 }]),
    endEl(22),
    endEl(19),
    endEl(16),
    endEl(14),
    endEl(2),
  ]);

  return Buffer.concat([u16le(0x0003), u16le(8), u32le(8 + body.length), body]);
}

/** Builds a valid ZIP/APK buffer with optional DEFLATE compression and APK Signing Block v2/v3. */
function buildSyntheticApk(files) {
  const localParts = [];
  const cdParts = [];
  let offset = 0;

  for (const f of files) {
    const nameBuf = Buffer.from(f.name, "utf8");
    const raw = Buffer.isBuffer(f.data) ? f.data : Buffer.from(f.data);
    const method = f.deflate ? 8 : 0;
    const comp = f.deflate ? zlib.deflateRawSync(raw) : raw;

    const localHdr = Buffer.concat([
      u32le(0x04034b50),
      u16le(20),
      u16le(0),
      u16le(method),
      u16le(0),
      u16le(0),
      u32le(0), // crc
      u32le(comp.length),
      u32le(raw.length),
      u16le(nameBuf.length),
      u16le(0),
      nameBuf,
      comp,
    ]);
    localParts.push(localHdr);

    const cdHdr = Buffer.concat([
      u32le(0x02014b50),
      u16le(20),
      u16le(20),
      u16le(0),
      u16le(method),
      u16le(0),
      u16le(0),
      u32le(0),
      u32le(comp.length),
      u32le(raw.length),
      u16le(nameBuf.length),
      u16le(0),
      u16le(0),
      u16le(0),
      u16le(0),
      u32le(0),
      u32le(offset),
      nameBuf,
    ]);
    cdParts.push(cdHdr);
    offset += localHdr.length;
  }

  // Build APK Signing Block carrying v2 (0x7109871a) + v3 (0xf05368c0)
  const pairV2 = Buffer.concat([u64le(4 + 4), u32le(0x7109871a), Buffer.from("v2ok")]);
  const pairV3 = Buffer.concat([u64le(4 + 4), u32le(0xf05368c0), Buffer.from("v3ok")]);
  const pairs = Buffer.concat([pairV2, pairV3]);
  const blockSize = pairs.length + 8 + 16;
  const sigBlock = Buffer.concat([
    u64le(blockSize),
    pairs,
    u64le(blockSize),
    Buffer.from("APK Sig Block 42", "ascii"),
  ]);

  const cdOffset = offset + sigBlock.length;
  const cdBuf = Buffer.concat(cdParts);
  const eocd = Buffer.concat([
    u32le(0x06054b50),
    u16le(0),
    u16le(0),
    u16le(files.length),
    u16le(files.length),
    u32le(cdBuf.length),
    u32le(cdOffset),
    u16le(0),
  ]);

  return Buffer.concat([...localParts, sigBlock, cdBuf, eocd]);
}

async function main() {
  const axml = buildSyntheticAxml();
  const apkBuf = buildSyntheticApk([
    { name: "AndroidManifest.xml", data: axml, deflate: true },
    { name: "classes.dex", data: Buffer.alloc(12000, 0x64), deflate: false },
    { name: "classes2.dex", data: Buffer.alloc(4000, 0x65), deflate: false },
    { name: "lib/arm64-v8a/libnative.so", data: Buffer.alloc(8000, 0x7f), deflate: false },
    { name: "lib/armeabi-v7a/libnative.so", data: Buffer.alloc(6000, 0x7e), deflate: false },
    { name: "res/drawable/ic_logo.xml", data: "<vector/>", deflate: true },
    { name: "assets/config.json", data: '{"env":"prod"}', deflate: true },
    { name: "META-INF/CERT.RSA", data: Buffer.alloc(256, 0xaa), deflate: false },
  ]);

  const readRange = async (offset, length) => {
    assert(length <= 1024 * 1024, "readRange must respect 1 MiB OpenIDEA limit");
    return new Uint8Array(apkBuf.subarray(offset, offset + length));
  };

  const report = await ApkParser.analyzeApk(readRange, apkBuf.length);

  assert.equal(report.entryCount, 8);
  assert.equal(report.dexCount, 2);
  assert.equal(report.signatures.v1, true);
  assert.equal(report.signatures.v2, true);
  assert.equal(report.signatures.v3, true);
  assert.equal(report.signatures.v3_1, false);

  assert.equal(report.abis.length, 2);
  assert.equal(report.abis[0].abi, "arm64-v8a");
  assert.equal(report.abis[0].compressed, 8000);
  assert.equal(report.abis[1].abi, "armeabi-v7a");

  assert(report.manifest, "AndroidManifest.xml should be decoded");
  assert.equal(report.manifest.packageName, "com.owliao.shop");
  assert.equal(report.manifest.versionName, "2.4.0");
  assert.equal(report.manifest.versionCode, "42");
  assert.equal(report.manifest.minSdkVersion, "24");
  assert.equal(report.manifest.targetSdkVersion, "35");
  assert.equal(report.manifest.debuggable, true);
  assert.deepEqual(report.manifest.permissions, ["android.permission.INTERNET"]);
  assert.equal(report.manifest.launcherActivity, ".MainActivity");
  assert.equal(report.manifest.activities.length, 1);
  assert.equal(report.manifest.activities[0].exported, true);
  assert.equal(report.manifest.activities[0].isLauncher, true);
  assert(report.manifestXml.includes('package="com.owliao.shop"'));
  assert(report.manifestXml.includes('android:name=".MainActivity"'));

  console.log("APK PARSER TESTS PASS (ZIP + SigningBlock v1/v2/v3 + DEFLATE + AXML + ABI)");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
