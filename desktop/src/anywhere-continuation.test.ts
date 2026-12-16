import { describe, expect, it } from "vitest";
import {
  formatPlanStartLabel,
  summarizeRequirement,
} from "@/lib/continuation-view";
import { formatMemoryScopeLabel } from "@/lib/memory-view";

describe("anywhere continuation view helpers", () => {
  it("formats legacy, last-chapter, and branch plan start labels", () => {
    expect(formatPlanStartLabel({})).toBe("全书末尾续写");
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
});
