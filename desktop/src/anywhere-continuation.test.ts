import { describe, expect, it } from "vitest";
import {
  formatPlanStartLabel,
  resolveChapterInput,
  summarizeRequirement,
} from "@/lib/continuation-view";
import { formatMemoryScopeLabel } from "@/lib/memory-view";

describe("anywhere continuation view helpers", () => {
  it("formats legacy, last-chapter, and branch plan start labels", () => {
    expect(formatPlanStartLabel({})).toBe("全书末尾续写");
    expect(formatPlanStartLabel({ continuationScope: "project_end", startChapterNumber: 30, firstChapterNumber: 31 })).toBe("从第 31 章开始");
    expect(
      formatPlanStartLabel({
        startChapterNumber: 12,
        isBranch: false,
      }),
    ).toBe("从第 12 章开始");
    expect(
      formatPlanStartLabel({
        startChapterNumber: 5,
        isBranch: true,
      }),
    ).toBe("从第 5 章开始（创作分支）");
  });

  it("summarizes creation requirements cleanly", () => {
    expect(summarizeRequirement("")).toBe("");
    expect(summarizeRequirement("  改道江南\n保留苏青伏笔  ")).toBe(
      "改道江南 保留苏青伏笔",
    );
    expect(summarizeRequirement("一".repeat(120), 20)).toBe(`${"一".repeat(20)}…`);
  });

  it("formats original and creation memory scope labels", () => {
    expect(formatMemoryScopeLabel({})).toBe("原著记忆");
    expect(formatMemoryScopeLabel({ layer: "original" })).toBe("原著记忆");
    expect(
      formatMemoryScopeLabel({ layer: "creation", planTitle: "江南暗线" }),
    ).toBe("创作记忆 · 江南暗线");
    expect(formatMemoryScopeLabel({ layer: "creation", planTitle: null })).toBe(
      "创作记忆",
    );
  });

  it("resolves multi-volume chapters by global ordinal or title keyword", () => {
    const chapters = [
      { id: "v1c1", normalizedIndex: 1, volumeTitle: "第一卷", rawTitle: "第一章 山门" },
      { id: "v1c2", normalizedIndex: 2, volumeTitle: "第一卷", rawTitle: "第二章 令牌" },
      { id: "v2c1", normalizedIndex: 1, volumeTitle: "第二卷", rawTitle: "第一章 江南" },
      { id: "v2c2", normalizedIndex: 2, volumeTitle: "第二卷", rawTitle: "第二章 春暖" },
    ];
    // 空输入默认末章（全书第 4 章，即使 normalizedIndex 只有 2）
    const def = resolveChapterInput(chapters, "");
    expect(def.chapter?.id).toBe("v2c2");
    expect(def.ordinal).toBe(4);
    // 全书序号 3 精准命中第二卷第一章
    const byOrd = resolveChapterInput(chapters, "3");
    expect(byOrd.chapter?.id).toBe("v2c1");
    expect(byOrd.ordinal).toBe(3);
    // 关键词匹配多卷同名「第一章」返回全部候选
    const byTitle = resolveChapterInput(chapters, "第一章");
    expect(byTitle.matches.map((m) => m.ordinal)).toEqual([1, 3]);
    // 卷名 + 关键词组合精准命中
    const byVol = resolveChapterInput(chapters, "第二卷 春暖");
    expect(byVol.chapter?.id).toBe("v2c2");
    // 越界序号给出清晰提示
    expect(resolveChapterInput(chapters, "99").error).toContain("共 4 章");
  });
});
