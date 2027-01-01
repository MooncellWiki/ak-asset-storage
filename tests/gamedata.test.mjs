import assert from "node:assert/strict";
// eslint-disable-next-line test/no-import-node-test -- Run with node --test, without Vitest.
import { it } from "node:test";
import {
  gamedataPath,
  gamedataVersions,
  parseAssetPath,
} from "../app/common/assetPath.ts";

it("only version directories appear after latest, newest first", () => {
  const dirs = ["26-11-28", "JP", "KR", "latest", "TW", "26-12-03", "EN"];
  assert.deepEqual(gamedataVersions(dirs), ["26-12-03", "26-11-28"]);
});

it("changing region and version keeps the table's relative path", () => {
  const cn = parseAssetPath("gamedata/latest/excel/test.json");
  assert.equal(cn.region, "CN");
  assert.equal(
    gamedataPath("JP", "latest", cn.relative),
    "gamedata/JP/latest/excel/test.json",
  );

  const jp = parseAssetPath("gamedata/JP/26-12-03/excel/test.json");
  assert.equal(jp.region, "JP");
  assert.equal(jp.version, "26-12-03");
  assert.equal(jp.root, "gamedata/JP/26-12-03");
  assert.equal(
    gamedataPath(jp.region, "26-11-28", jp.relative),
    "gamedata/JP/26-11-28/excel/test.json",
  );
  assert.equal(
    gamedataPath("CN", "latest", jp.relative),
    "gamedata/latest/excel/test.json",
  );
});

it("bare gamedata directories open latest and raw stays separate", () => {
  assert.equal(parseAssetPath("gamedata").root, "gamedata/latest");
  assert.equal(parseAssetPath("gamedata/KR").root, "gamedata/KR/latest");
  assert.equal(parseAssetPath("raw/JP/test.json").relative, "JP/test.json");
});
