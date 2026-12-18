import { describe, expect, it } from "vitest";
import type { ChapterSummary } from "@/lib/chapters-view";
import { forkMatch } from "@/components/projects/project-fork";

const chapters = ["上卷", "下卷", "尾声"].map((volumeTitle, i) => ({
  id: String(i), volumeTitle, normalizedIndex: 1, rawTitle: "第一章",
})) as ChapterSummary[];

describe("分叉章定位", () => {
  it("按全书顺序返回唯一章节，接受全角数字和首尾空白", () => {
    expect(forkMatch(chapters, " ２ ")).toEqual({ chapter: chapters[1], ordinal: 2 });
  });
  it.each(["", "  ", "1.2", "-1", "0", "3", "4", "下卷"])("拒绝 %s", input => {
    expect(typeof forkMatch(chapters, input)).toBe("string");
  });
  it("空项目和单章项目无法分叉", () => {
    expect(forkMatch([], "1")).toContain("至少需要两章");
    expect(forkMatch(chapters.slice(0, 1), "1")).toContain("至少需要两章");
  });
});
