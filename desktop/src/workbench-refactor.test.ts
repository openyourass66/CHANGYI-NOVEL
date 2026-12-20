import { describe, expect, it } from "vitest";
import { parsePastedSettingDoc } from "./lib/memory-import/paste";
import { extractGuardrails } from "./components/projects/continuation/creation-settings-drawer";
import { taskLabels } from "./workflow-progress";

describe("parsePastedSettingDoc", () => {
  it("splits markdown headings into 5 core memory categories without tokens", () => {
    const doc = `
## 人物档案
- 陈承一：道士，饿鬼墓一战桃木剑折断，目前仅剩残符与三清铃。
- 如月：随行阴魂，与十年前青石古镇旧案有关。

## 世界与规则
道术施法须守规矩与代价，阴魂离墓久留会遭阴气反噬。

## 时间线
第 142 章：饿鬼墓坍塌，二人脱身。

## 未解悬念
- 青石古镇旧案：十年前镇压如月的真正幕后术士。

## 文风指南
第一人称口语化叙述，冷幽默夹杂民俗惊悚。
`;
    const cards = parsePastedSettingDoc(doc);
    expect(cards.length).toBe(6);
    expect(cards.filter((c) => c.category === "character").map((c) => c.title)).toEqual([
      "陈承一",
      "如月",
    ]);
    expect(cards.find((c) => c.category === "story-bible")?.title).toBe("世界与规则");
    expect(cards.find((c) => c.category === "timeline")?.title).toBe("时间线");
    expect(cards.find((c) => c.category === "thread")?.title).toBe("青石古镇旧案");
    expect(cards.find((c) => c.category === "style")?.title).toBe("文风指南");
  });

  it("saves plain text without headings as a single story-bible card", () => {
    const cards = parsePastedSettingDoc("全书采用低魔民俗设定，严禁无代价秒杀。");
    expect(cards).toHaveLength(1);
    expect(cards[0].category).toBe("story-bible");
    expect(cards[0].title).toBe("核心设定总览");
  });
});

describe("extractGuardrails & workflow labels", () => {
  it("applies safe defaults when creation settings omit guardrail fields", () => {
    const g = extractGuardrails(null);
    expect(g).toEqual({
      autoFixMode: "error_only",
      batchReview: true,
      batchMemory: true,
      coreMemoryFirst: true,
      maxChaptersPerRun: 30,
      targetDraftChars: 2000,
      chaptersPerRound: 4,
    });
  });

  it("registers style-sample and full-arc-check labels", () => {
    expect(taskLabels["style-sample"]).toBe("抽样生成文风指南");
    expect(taskLabels["full-arc-check"]).toBe("全篇通查");
  });
});
