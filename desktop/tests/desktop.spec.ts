import { test, expect } from "@playwright/test";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { createServer } from "node:http";

test.beforeEach(async ({ page }) => {
  const directory = await mkdtemp(path.join(os.tmpdir(), "changyi-native-e2e-"));
  const process = spawn(path.resolve("src-tauri/target/debug/examples/test-workspace.exe"), [directory], { windowsHide: true, stdio: ["pipe", "pipe", "pipe"] });
  const pending: { resolve: (value: unknown) => void; reject: (error: Error) => void }[] = [];
  const lines = createInterface({ input: process.stdout });
  const exports: { fileName: string; text: string }[] = [];
  await page.exposeFunction("readNativeExports", () => exports);
  lines.on("line", (line) => pending.shift()?.resolve(JSON.parse(line)));
  process.on("error", (error) => { for (const waiter of pending.splice(0)) waiter.reject(error); });
  process.on("exit", () => { for (const waiter of pending.splice(0)) waiter.reject(new Error("Native test workspace stopped")); });
  await page.exposeFunction("nativeTestInvoke", (command: string, args: { request?: unknown; fileName?: string; text?: string; projectId?: string; format?: string }) => {
    if (command === "get_storage") return { supported: true, dataDir: directory, needsSetup: false };
    if (command === "save_text") { exports.push({ fileName: args.fileName!, text: args.text! }); return true; }
    if (command === "save_export") { exports.push({ fileName: `project.${args.format}`, text: JSON.stringify(args) }); return true; }
    if (command !== "api_request") return null;
    return new Promise((resolve, reject) => {
      pending.push({ resolve, reject });
      process.stdin.write(JSON.stringify(args.request) + "\n");
    });
  });
  await page.addInitScript(() => {
    const target = window as unknown as { isTauri: boolean; __TAURI_INTERNALS__: unknown; nativeTestInvoke: unknown };
    target.isTauri = true;
    target.__TAURI_INTERNALS__ = { invoke: target.nativeTestInvoke, metadata: { currentWindow: { label: "main" } } };
  });
  page.on("close", () => {
    lines.close();
    process.stdin.end();
    process.once("exit", () => { void rm(directory, { recursive: true, force: true }); });
  });
});

async function createProject(page: import("@playwright/test").Page, name: string) {
  await page.goto("/");
  await page.getByRole("button", { name: "新建项目", exact: true }).first().click();
  await page.getByLabel("项目名称").fill(name);
  await page.getByRole("button", { name: "创建", exact: true }).click();
  await page.getByRole("button", { name: "知道了", exact: true }).click();
  await expect(page.getByRole("heading", { name, exact: true })).toBeVisible();
}

async function chooseDirectionAction(page: import("@playwright/test").Page, name: string) {
  await page.getByRole("button", { name: "更多方向操作" }).click();
  await page.getByRole("menuitem", { name }).click();
}

async function setFixedLength(page: import("@playwright/test").Page, count: number) {
  await page.getByRole("button", { name: "打开创作设置" }).click();
  await page.getByLabel("选择篇幅模式").click();
  await page.getByRole("option", { name: "指定章数…", exact: true }).click();
  await page.getByLabel("指定续写章数").fill(String(count));
  await page.getByRole("button", { name: "保存设置", exact: true }).click();
  await page.getByRole("button", { name: "知道了", exact: true }).click();
}

test("从全书章号创建独立分支并查看原项目", async ({ page }) => {
  await createProject(page, "北行原著");
  await page.locator('input[type="file"]').setInputFiles({
    name: "北行.txt", mimeType: "text/plain",
    buffer: Buffer.from("第一章 渡口\n林舟走到渡口。\n第二章 风雪\n大雪封山。\n第三章 归途\n林舟回家。"),
  });
  await page.getByRole("button", { name: "导入并解析" }).click();
  await page.getByRole("button", { name: "知道了", exact: true }).click();
  await page.getByRole("link", { name: "续写创作", exact: true }).click();
  await expect(page.getByText(/从第 4 章续写/)).toBeVisible();
  await page.getByRole("button", { name: "创建分支项目" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("全书章号").fill("3");
  await expect(dialog).toContainText("已是末章");
  await dialog.getByLabel("全书章号").fill(" ２ ");
  await expect(dialog).toContainText("风雪");
  await expect(dialog).not.toContainText("归途");
  await dialog.getByLabel("新项目名称").fill("北行支线");
  await dialog.getByLabel("创作要求（可选）").fill("继续向北");
  await dialog.getByRole("button", { name: "创建并进入项目" }).click();
  await expect(page.getByRole("heading", { name: "北行支线" })).toBeVisible();
  await expect(page.getByText("分支自《北行原著》第 2 章 · 续写第 3 章起")).toBeVisible();
  await page.getByRole("button", { name: "打开创作设置" }).click();
  await expect(page.locator("#drawer-redline")).toHaveValue("继续向北");
  await page.getByRole("button", { name: "关闭创作设置" }).click();
  await expect(page.getByRole("button", { name: "创建分支项目" })).toHaveCount(0);
  await chooseDirectionAction(page, "查看原项目");
  await expect(page.getByRole("heading", { name: "北行原著" })).toBeVisible();
});

test("从历史分支复制并继续使用原有草稿和问题证据", async ({ page }) => {
  await page.goto("/");
  const sourceId = await page.evaluate(async () => {
    const outline = { index: 1, title: "船灯", summary: "林舟在渡口登船", beats: [], relatedThreads: [],
      sourceRelation: "adapt", originalChapterRef: "原著第 3 章" };
    const response = await fetch("/api/projects/restore", {
      method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({
        app: "novel-continuation", exportVersion: 2, project: { name: "渡口旧书" },
        chapters: [
          { id: "one", rawTitle: "第一章 来信", content: "林舟收到密信。" },
          { id: "two", rawTitle: "第二章 渡口", content: "林舟抵达渡口。" },
          { id: "three", rawTitle: "第三章 赴京", content: "林舟启程赴京。" },
        ],
        continuationPlans: [
          { id: "old", direction: "改道江南", startChapterId: "two", startChapterNumber: 2,
            firstChapterNumber: 3, creationRequirement: "沿水路南下", branchMode: "follow_mainline",
            refEndChapterNumber: 3, outline: [outline] },
          { id: "invalid", direction: "编号冲突方向", startChapterId: "two", startChapterNumber: 2, firstChapterNumber: 4 },
        ],
        draftChapters: [{ id: "draft", planId: "old", index: 1, title: "船灯", content: "船灯照亮水面。", outlineItem: outline }],
        memoryEntries: [{ id: "memory", layer: "creation", planId: "old", title: "船灯", content: "船灯为渡口信号。" }],
        continuityIssues: [{ draftId: "draft", description: "确认两次点灯的时间", severity: "warning",
          evidence: [{ kind: "draft", draftId: "draft", excerpt: "船灯照亮水面。" }, { kind: "memory", entryId: "memory" }] }],
      }),
    });
    if (!response.ok) throw new Error(await response.text());
    return (await response.json()).project.id as string;
  });
  await page.goto(`/#/projects/${sourceId}/continuation`);
  await expect(page.getByRole("button", { name: "复制为独立项目" })).toHaveCount(0);
  await chooseDirectionAction(page, "查看历史分支");
  const copyButton = (direction: string) => page.getByRole("listitem").filter({ hasText: direction })
    .getByRole("button", { name: "复制为独立项目", exact: true });
  const dialog = page.getByRole("dialog");
  await copyButton("编号冲突方向").click();
  await dialog.getByLabel("新项目名称").fill("编号冲突副本");
  await dialog.getByRole("button", { name: "复制并进入项目" }).click();
  await expect(dialog.getByRole("alert")).toContainText("无法保留原有章号");
  await expect(dialog.getByLabel("新项目名称")).toHaveValue("编号冲突副本");
  await dialog.getByRole("button", { name: "取消", exact: true }).click();

  await copyButton("改道江南").click();
  await expect(dialog).toContainText("已有草稿可能包含当时参考的原著后续情节");
  await dialog.getByLabel("新项目名称").fill("江南稿");
  await dialog.getByRole("button", { name: "复制并进入项目" }).click();
  await expect(page.getByRole("heading", { name: "江南稿", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "打开创作设置" }).click();
  await expect(page.locator("#drawer-redline")).toHaveValue("沿水路南下");
  await page.getByRole("button", { name: "关闭创作设置" }).click();
  await expect(page.getByText(/分支自《渡口旧书》第 2 章/)).toBeVisible();
  await page.getByRole("tab", { name: /章纲规划/ }).click();
  await expect(page.getByText("第 3 章 · 船灯")).toBeVisible();
  await expect(page.getByText("原著第 3 章", { exact: false })).toHaveCount(0);
  await page.getByRole("tab", { name: /正文草稿/ }).click();
  await expect(page.getByText("船灯照亮水面。", { exact: true })).toBeVisible();
  await page.getByRole("tab", { name: /审查与记忆/ }).click();
  await expect(page.getByText("确认两次点灯的时间", { exact: true })).toBeVisible();
  await expect(page.getByRole("link", { name: "查看关联记忆条目" })).toBeVisible();
  await chooseDirectionAction(page, "查看原项目");
  await chooseDirectionAction(page, "查看历史分支");
  await expect(copyButton("改道江南")).toBeVisible();
});

test("project, document Worker, native database, chapter correction, and navigation", async ({ page }) => {
  await createProject(page, "迁移验收小说");
  await page.locator('input[type="file"]').setInputFiles({ name: "小说.txt", mimeType: "text/plain", buffer: Buffer.from("第一章 开始\n甲😀乙丙\n\n第二章 回来\n他回到了故乡。") });
  await page.getByRole("button", { name: "导入并解析" }).click();
  await expect(page.getByText("已解析 2 个章节", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "知道了", exact: true }).click();
  await expect(page.getByLabel("第一章 开始 正文（只读）")).toContainText("甲😀乙丙");
  await page.getByRole("button", { name: "重命名章节" }).click();
  await page.getByRole("dialog").locator("input").fill("第一章 新标题");
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await page.getByRole("button", { name: "知道了", exact: true }).click();
  await expect(page.getByLabel("第一章 新标题 正文（只读）")).toContainText("甲😀乙丙");
  await page.getByRole("link", { name: "设置", exact: true }).click();
  await page.getByRole("link", { name: "返回项目", exact: true }).click();
  await expect(page.getByLabel("第一章 新标题 正文（只读）")).toContainText("甲😀乙丙");
  await page.getByRole("button", { name: "导出", exact: true }).click();
  await page.getByRole("menuitem", { name: "导出项目数据（JSON）" }).click();
  await expect(page.getByRole("dialog")).toContainText("不包含独立作品库");
  await expect(page.getByRole("dialog")).toContainText(".changyi-storage.json");
  const exported = await page.evaluate(() => (window as unknown as { readNativeExports: () => Promise<{fileName:string}[]> }).readNativeExports());
  expect(exported.some((file) => file.fileName === "project.json")).toBeTruthy();
  await page.getByRole("button", { name: "知道了", exact: true }).click();
  await page.screenshot({ path: ".verify/chapters.png", fullPage: true });
});

function pdfFixture() {
  const stream = "BT /F1 12 Tf 72 720 Td (Chapter one. This is a PDF import compatibility test with enough text.) Tj ET";
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    `<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`,
  ];
  let content = "%PDF-1.4\n";
  const offsets = [0];
  objects.forEach((object, i) => { offsets.push(Buffer.byteLength(content)); content += `${i + 1} 0 obj\n${object}\nendobj\n`; });
  const xref = Buffer.byteLength(content);
  content += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`;
  content += offsets.slice(1).map((offset) => `${offset.toString().padStart(10, "0")} 00000 n \n`).join("");
  content += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(content);
}

test("PDF.js loads its Worker and font assets in the production frontend", async ({ page }) => {
  await createProject(page, "PDF验收小说");
  await page.locator('input[type="file"]').setInputFiles({ name: "sample.pdf", mimeType: "application/pdf", buffer: pdfFixture() });
  await page.getByRole("button", { name: "导入并解析" }).click();
  await expect(page.getByText("已解析 1 个章节", { exact: true })).toBeVisible({ timeout: 30_000 });
  await page.getByRole("button", { name: "知道了", exact: true }).click();
  await expect(page.locator(".reading-surface")).toContainText("PDF import compatibility test");
});

test("memory workbench saves revisions, knowledge, and imported notes", async ({ page }) => {
  await createProject(page, "记忆验收小说");
  await page.getByRole("link", { name: "故事记忆", exact: true }).click();
  await expect(page.getByRole("heading", { name: "记忆验收小说" })).toBeVisible();
  await page.getByRole("button", { name: "新建条目" }).first().click();
  await page.locator("#mem-title").fill("旧城");
  await page.locator("#mem-key").fill("city");
  await page.locator("#mem-content").fill("城门朝东");
  await page.getByRole("button", { name: "创建", exact: true }).click();
  await page.getByRole("button", { name: "知道了" }).click();
  await expect(page.getByText("城门朝东")).toBeVisible();
  await page.getByRole("button", { name: /旧城.*城门朝东/ }).click();
  await page.locator("#mem-content").fill("城门朝西");
  await page.getByRole("button", { name: "保存新版本" }).click();
  await page.getByRole("button", { name: "知道了" }).click();
  await page.getByRole("button", { name: /旧城.*城门朝西/ }).click();
  await page.getByRole("button", { name: "查看历史" }).click();
  await expect(page.getByText("城门朝东")).toBeVisible();
  await page.getByRole("button", { name: "取消", exact: true }).click();
  await page.getByRole("tab", { name: /人物认知/ }).click();
  await page.getByLabel("人物", { exact: true }).fill("林舟");
  await page.getByLabel("信息条目").fill("知道旧城入口");
  await page.getByRole("button", { name: "添加", exact: true }).click();
  await page.getByRole("button", { name: "知道了" }).click();
  await expect(page.getByText("知道旧城入口")).toBeVisible();
  await page.getByRole("button", { name: "导入 / 粘贴设定文档" }).click();
  await page.getByRole("tab", { name: "上传 .md / .txt 文件" }).click();
  await page.getByRole("dialog").locator('input[type="file"]').setInputFiles({ name: "设定集.md", mimeType: "text/markdown", buffer: Buffer.from("# 设定集\n## 禁忌\n- 入夜不得出门\n") });
  await page.getByRole("button", { name: "导入 1 个文件" }).click();
  await page.getByRole("button", { name: "知道了" }).click();
  await expect(page.getByText(/导入 1 条 · 跳过 0 条/)).toBeVisible();
  await page.getByRole("button", { name: "完成" }).click();
  await page.getByRole("tab", { name: /^故事记忆/ }).click();
  await expect(page.getByRole("button", { name: /入夜不得出门/ })).toBeVisible();
});

test("settings creates and edits an encrypted model profile", async ({ page }) => {
  await page.goto("/#/settings");
  await expect(page.getByText("还没有模型档案")).toBeVisible();
  await expect(page.getByText("完整备份", { exact: true })).toBeVisible();
  await expect(page.getByText(/完整工作区保留项目、独立作品库/)).toBeVisible();
  await page.getByRole("button", { name: "新增档案" }).first().click();
  await page.locator("#pf-name").fill("本地测试");
  await page.locator("#pf-provider").click();
  await page.getByRole("option", { name: /Ollama/ }).click();
  await page.locator("#pf-model").fill("qwen-test");
  await page.getByRole("button", { name: "创建档案" }).click();
  await page.getByRole("button", { name: "知道了" }).click();
  await expect(page.getByText("本地测试", { exact: true })).toBeVisible();
  await expect(page.getByText("qwen-test")).toBeVisible();
  await page.getByRole("button", { name: "本地测试 的操作" }).click();
  await page.getByRole("menuitem", { name: "编辑" }).click();
  await page.locator("#pf-name").fill("本地模型");
  await page.getByRole("button", { name: "保存修改" }).click();
  await page.getByRole("button", { name: "知道了" }).click();
  await expect(page.getByText("本地模型", { exact: true })).toBeVisible();
});

test("analysis calls a local model and shows a proposal for review", async ({ page }) => {
  let requests = 0;
  const server = createServer((_request, response) => {
    const content = requests++ === 0
      ? JSON.stringify({
        chapters: [{
          summary: "主角回到故乡。", excerpt: "回到故乡",
          characters: [], settings: [], threads: [], glossary: [],
        }],
      })
      : JSON.stringify({
        overview: "主角已归乡。", endingState: "主角抵达故乡。",
        unresolved: [], constraints: ["故乡位于北方"], choices: [], ambiguities: [],
      });
    response.writeHead(200, { "Content-Type": "application/json" });
    response.end(JSON.stringify({ choices: [{ message: { content } }], usage: { total_tokens: 50 } }));
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("Mock model address unavailable");
    await createProject(page, "分析验收小说");
    await page.locator('input[type="file"]').setInputFiles({ name: "小说.txt", mimeType: "text/plain", buffer: Buffer.from("第一章 故乡\n他回到故乡。") });
    await page.getByRole("button", { name: "导入并解析" }).click();
    await expect(page.getByText("已解析 1 个章节", { exact: true })).toBeVisible();
    await page.getByRole("button", { name: "知道了" }).click();
    await page.evaluate(async (baseUrl) => {
      const response = await fetch("/api/model-profiles", {
        method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "本地验收模型", provider: "ollama", model: "mock", baseUrl, isLocal: true }),
      });
      if (!response.ok) throw new Error(await response.text());
    }, `http://127.0.0.1:${address.port}/v1`);
    await page.getByRole("link", { name: "设置", exact: true }).click();
    await page.getByLabel("自动采纳无冲突记忆（含原著提取与续写新记忆）").uncheck();
    await page.getByLabel("分析后自动统合全书").uncheck();
    await expect(page.getByText("整项完成或需要选择时播放提醒", { exact: true })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "试听提醒" })).toHaveCount(0);
    await page.getByRole("link", { name: "返回项目", exact: true }).click();
    await page.getByRole("link", { name: "故事记忆", exact: true }).click();
    await page.getByRole("button", { name: "AI 提取记忆" }).click();
    await page.getByRole("menuitem", { name: /AI 提取原著记忆/ }).click();
    await expect(page.getByText("自动化配置", { exact: true })).toHaveCount(0);
    await page.getByRole("button", { name: "开始章节理解", exact: true }).click();
    await expect(page.getByText("主角回到故乡。", { exact: true })).toBeVisible({ timeout: 15_000 });
    await expect(page.getByText(/第 1 章：回到故乡/)).toBeVisible();
    await page.getByRole("button", { name: "采纳", exact: true }).click();
    await page.getByRole("button", { name: "知道了" }).click();
    await page.getByRole("button", { name: "关闭并刷新记忆" }).click();
    await page.getByRole("button", { name: /^章节笔记索引/ }).click();
    await expect(page.getByText("主角回到故乡。", { exact: true })).toBeVisible();
    await page.getByRole("button", { name: "AI 提取记忆" }).click();
    await page.getByRole("menuitem", { name: /AI 提取原著记忆/ }).click();
    await page.getByRole("button", { name: /全书统合/ }).first().click();
    await page.getByRole("button", { name: "开始全书统合" }).click();
    await expect(page.getByText("主角已归乡。", { exact: true })).toBeVisible({ timeout: 15_000 });
    expect(requests).toBe(2);
  } finally {
    server.close();
  }
});

test("long creation requirements and direction documents can be collapsed", async ({ page }) => {
  await createProject(page, "长创作要求验收");
  await page.locator('input[type="file"]').setInputFiles({
    name: "原作.txt",
    mimeType: "text/plain",
    buffer: Buffer.from("第一章 渡口\n林舟走到渡口。"),
  });
  await page.getByRole("button", { name: "导入并解析" }).click();
  await page.getByRole("button", { name: "知道了", exact: true }).click();
  await page.getByRole("link", { name: "续写创作", exact: true }).click();
  await expect(page.locator("#drawer-redline")).toHaveCount(0);
  await page.getByRole("button", { name: "打开创作设置" }).click();
  const requirementField = page.locator("#drawer-redline");
  const requirement = "保留原著伏笔与时间线。\n".repeat(100) + "保留文档末尾的约定。";
  await requirementField.fill(requirement);
  await page.getByRole("button", { name: "保存设置", exact: true }).click();
  await page.getByRole("button", { name: "知道了", exact: true }).click();
  await page.reload();
  await page.getByRole("button", { name: "打开创作设置" }).click();
  await expect(page.locator("#drawer-redline")).toHaveValue(requirement);
  await page.getByRole("button", { name: "关闭创作设置" }).click();

  await page.getByRole("button", { name: "新建续写方向" }).click();
  const directionDocument = "主角循着旧地图追查线索。\n".repeat(100) + "最后在渡口与同行者重逢。";
  const directionField = page.locator("#direction-summary");
  await page.getByLabel("方向名称").fill("渡口重逢");
  await directionField.fill(directionDocument);
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await expect(page.getByLabel("选择当前方向")).toContainText("渡口重逢");

  await page.getByRole("button", { name: "打开创作设置" }).click();
  await expect(page.locator("#drawer-blueprint")).toHaveValue(directionDocument);
  await expect(page.locator("#drawer-redline")).toHaveValue(requirement);
  await page.getByRole("button", { name: "关闭创作设置" }).click();
});

test("continuation saves a manual direction and outline", async ({ page }) => {
  await createProject(page, "方向验收小说");
  await page.getByRole("link", { name: "续写创作" }).click();
  await page.getByRole("button", { name: "打开创作设置" }).click();
  await expect(page.getByLabel("选择篇幅模式")).toContainText("按蓝图自然完结");
  await page.getByLabel("选择篇幅模式").click();
  await page.getByRole("option", { name: "指定章数…", exact: true }).click();
  await page.getByLabel("指定续写章数").fill("12");
  await expect(page.getByLabel("指定续写章数")).toHaveValue("12");
  await page.getByLabel("选择篇幅模式").click();
  await page.getByRole("option", { name: /按蓝图自然完结/ }).click();
  await expect(page.getByLabel("指定续写章数")).toHaveCount(0);
  await page.getByRole("button", { name: "取消", exact: true }).click();
  await page.getByRole("button", { name: "新建续写方向" }).click();
  await page.locator("#direction-name").fill("追查旧案");
  await page.locator("#direction-summary").fill("主角回到旧城，查清十年前的失踪案。");
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await expect(page.getByLabel("选择当前方向")).toContainText("追查旧案");
  await page.getByRole("tab", { name: /章纲规划/ }).click();
  await page.getByRole("button", { name: "编辑章纲" }).click();
  await page.getByRole("button", { name: "添加一章" }).click();
  await page.getByPlaceholder("章节标题").fill("重返旧城");
  await page.getByPlaceholder("本章概要").fill("主角找到第一条线索。");
  await page.getByRole("button", { name: "保存章纲" }).click();
  await page.getByRole("button", { name: "知道了" }).click();
  await expect(page.getByText("第 1 章 · 重返旧城")).toBeVisible();
});

test("draft generation, continuity evidence, and memory extraction use the native backend", async ({ page }) => {
  const outputs = [
    { title: "城门", content: "他沿着熟悉的街道缓缓前行，旧城的石墙仍带着雨后的凉意。远处钟声响起，提醒他十年前的线索还没有结束。他停在城门前，决定先去寻找当年的目击者。".repeat(30) },
    { issues: [{ category: "设定", severity: "warning", description: "城门状态需要核对", draftExcerpts: ["他停在城门前"], memoryRefs: ["M1"] }] },
    { summary: "主角来到城门寻找目击者。", items: [{ category: "timeline", key: "city-gate-visit", title: "城门寻证", content: "主角寻找目击者。" }] },
  ];
  let requests = 0;
  const server = createServer((_request, response) => {
    response.writeHead(200, { "Content-Type": "application/json" });
    response.end(JSON.stringify({ choices: [{ message: { content: JSON.stringify(outputs[requests++]) } }] }));
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("Mock endpoint unavailable");
    await createProject(page, "草稿验收小说");
    await page.evaluate(async (baseUrl) => {
      const id = location.hash.match(/projects\/([^/?]+)/)![1];
      const post = async (path: string, body: unknown, method = "POST") => {
        const response = await fetch(path, { method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
        if (!response.ok) throw new Error(await response.text());
        return response.json();
      };
      await post(`/api/projects/${id}/memory`, { category: "character", title: "主角", key: "hero", content: "已回旧城", status: "confirmed", citations: [] });
      await post("/api/settings/automation", { autoAccept: false }, "PATCH");
      const { plan } = await post(`/api/projects/${id}/plans`, { direction: "追查旧案", summary: "寻找目击者", select: true });
      await post(`/api/projects/${id}/plans/${plan.id}`, { outline: [{ title: "城门", summary: "主角来到城门", beats: [], relatedThreads: [] }] }, "PATCH");
      await post("/api/model-profiles", { name: "本地验收", provider: "ollama", model: "mock", baseUrl, isLocal: true });
    }, `http://127.0.0.1:${address.port}/v1`);
    await page.getByRole("link", { name: "续写创作" }).click();
    await page.getByRole("tab", { name: /正文草稿/ }).click();
    await page.getByRole("button", { name: /仅生成章纲对应正文/ }).click();
    await expect(page.getByText(/他沿着熟悉的街道缓缓前行/)).toBeVisible({ timeout: 15_000 });
    await page.getByRole("tab", { name: /审查与记忆/ }).click();
    await page.getByRole("button", { name: "重新体检" }).click();
    await expect(page.getByText("城门状态需要核对", { exact: true })).toBeVisible({ timeout: 15_000 });
    await expect(page.getByText(/他停在城门前/)).toBeVisible();
    await page.getByRole("button", { name: "标为已解决" }).click();
    await expect(page.getByText("已解决", { exact: true })).toBeVisible();
    await page.getByRole("button", { name: "立即沉淀本轮" }).click();
    await expect(page.getByText("主角寻找目击者。", { exact: true })).toBeVisible({ timeout: 15_000 });
    await page.getByRole("button", { name: "采纳", exact: true }).click();
    await page.getByRole("tab", { name: /正文草稿/ }).click();
    await page.getByRole("button", { name: "编辑正文" }).click();
    await page.getByLabel("章节正文").fill(outputs[0].content + "\n他在城门旁发现了新的路标。");
    await page.getByRole("button", { name: "保存修改" }).click();
    await page.getByRole("button", { name: "知道了", exact: true }).click();
    await expect(page.getByText(/他在城门旁发现了新的路标。/)).toBeVisible();
    await expect(page.getByText(/v2/)).toBeVisible();
    await page.getByRole("button", { name: "本章更多操作" }).click();
    await page.getByRole("menuitem", { name: "导出本方向 TXT" }).click();
    await page.getByRole("button", { name: "知道了", exact: true }).click();
    const saved = await page.evaluate(async () => (window as unknown as {
      readNativeExports: () => Promise<{fileName:string;text:string}[]>
    }).readNativeExports());
    expect(saved[0].fileName).toContain("追查旧案.txt");
    expect(saved[0].text).toContain("他停在城门前");
    expect(requests).toBe(3);
  } finally { server.close(); }
});


test("continuation steps isolate results by stage and selected direction", async ({ page }) => {
  await page.goto("/");
  const projectId = await page.evaluate(async () => {
    const outline = (title: string) => [{ index: 1, title, summary: `${title}的章纲内容`, beats: [], relatedThreads: [] }];
    const response = await fetch("/api/projects/restore", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({
      app: "novel-continuation", exportVersion: 2, project: { name: "步骤隔离验收" },
      continuationPlans: [{ id: "a", direction: "甲方向", status: "active", outline: outline("甲章") }, { id: "b", direction: "乙方向", outline: outline("乙章") }],
      draftChapters: [{ id: "da", planId: "a", index: 1, title: "甲章", content: "甲方向的草稿正文。" }, { id: "db", planId: "b", index: 1, title: "乙章", content: "乙方向的草稿正文。" }],
      continuityIssues: [{ draftId: "da", description: "甲方向独有问题", evidence: [{ kind: "draft", draftId: "da", excerpt: "甲证据" }] }, { draftId: "db", description: "乙方向独有问题", evidence: [] }],
      memoryProposals: [{ draftId: "da", content: "甲方向的记忆变化" }, { draftId: "db", content: "乙方向的记忆变化" }, { content: "原文分析提案应当隐藏" }],
    }) });
    if (!response.ok) throw new Error(await response.text());
    return (await response.json()).project.id as string;
  });
  await page.goto(`/#/projects/${projectId}/continuation`);
  await expect(page.getByText("甲方向的草稿正文。", { exact: true })).toBeVisible();
  await expect(page.getByText("乙方向的草稿正文。", { exact: true })).toHaveCount(0);
  await page.getByRole("tab", { name: /章纲规划/ }).click();
  await expect(page.getByText("甲章的章纲内容", { exact: true })).toBeVisible();
  await expect(page.getByText("乙章的章纲内容", { exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "编辑章纲" }).click();
  await page.getByPlaceholder("本章概要").fill("甲方向未保存的章纲");
  await page.getByLabel("选择当前方向").click();
  await page.getByRole("option", { name: /乙方向/ }).click();
  await expect(page.getByPlaceholder("本章概要")).toHaveCount(0);
  await expect(page.getByText("乙章的章纲内容", { exact: true })).toBeVisible();
  await page.getByLabel("选择当前方向").click();
  await page.getByRole("option", { name: /甲方向/ }).click();
  await expect(page.getByText("甲章的章纲内容", { exact: true })).toBeVisible();
  await page.getByRole("tab", { name: /审查与记忆/ }).click();
  await expect(page.getByText("甲方向独有问题", { exact: true })).toBeVisible();
  await expect(page.getByText(/甲证据/)).toBeVisible();
  await expect(page.getByText("乙方向独有问题", { exact: true })).toHaveCount(0);
  await expect(page.getByText("甲方向的记忆变化", { exact: true })).toBeVisible();
  await expect(page.getByText("原文分析提案应当隐藏", { exact: true })).toHaveCount(0);
  await page.getByLabel("选择当前方向").click();
  await page.getByRole("option", { name: /乙方向/ }).click();
  await expect(page.getByText("乙方向独有问题", { exact: true })).toBeVisible();
  await expect(page.getByText("甲方向独有问题", { exact: true })).toHaveCount(0);
  await expect(page.getByText("乙方向的记忆变化", { exact: true })).toBeVisible();
  await expect(page.getByText("甲方向的记忆变化", { exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "忽略", exact: true }).last().click();
  await expect.poll(async () => page.evaluate(async (id) => (await (await fetch(`/api/projects/${id}/proposals`)).json()).proposals.filter((proposal: { state: string }) => proposal.state === "pending").length, projectId)).toBe(2);
  await page.screenshot({ path: ".verify/continuation-memory-step.png", fullPage: true });
});

test("canceling cloud authorization dismisses it even after repeated repair clicks", async ({ page }) => {
  await page.goto("/");
  const projectId = await page.evaluate(async () => {
    async function post(path: string, body: unknown) {
      const response = await fetch(path, {
        method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body),
      });
      if (!response.ok) throw new Error(await response.text());
      return response.json();
    }
    const restored = await post("/api/projects/restore", {
      app: "novel-continuation", exportVersion: 2, project: { name: "云端修订授权验收" },
      continuationPlans: [{ id: "plan", direction: "测试方向", status: "active" }],
      draftChapters: [{ id: "draft", planId: "plan", index: 1, title: "渡口", content: "测试草稿正文。" }],
      continuityIssues: [{ draftId: "draft", severity: "warning", description: "测试时间矛盾", evidence: [] }],
    });
    await post(`/api/projects/${restored.project.id}/memory`, {
      category: "character", title: "测试人物", content: "主角正在渡口。", status: "confirmed", citations: [],
    });
    await post("/api/model-profiles", {
      provider: "openai-compatible", name: "云端测试", model: "mock",
      baseUrl: "https://example.invalid/v1", apiKey: "test-key", isLocal: false, isDefault: true,
    });
    return restored.project.id as string;
  });
  await page.goto(`/#/projects/${projectId}/continuation`);
  await page.getByRole("button", { name: "继续续写", exact: true }).click();
  const automatic = page.getByRole("dialog", { name: "发送到云端前请确认" });
  await expect(automatic).toContainText(/本次预计共 \d+–\d+ 次请求/);
  await expect(automatic).toContainText("发送内容包括创作红线、方向蓝图、相关原文和记忆以及续写正文");
  await automatic.getByRole("button", { name: "取消", exact: true }).click();
  await page.getByRole("tab", { name: /审查与记忆/ }).click();
  const repair = page.getByRole("button", { name: "AI 修订本章", exact: true });
  const state = await page.evaluateHandle(() => {
    const internals = (window as unknown as { __TAURI_INTERNALS__: {
      invoke: (command: string, args: { request?: { path?: string; method?: string } }) => Promise<unknown>;
    } }).__TAURI_INTERNALS__;
    const original = internals.invoke;
    const state = { previews: 0, launches: 0, release: () => {}, hold: true };
    internals.invoke = async (command, args) => {
      const request = args?.request;
      if (request?.path?.endsWith("/analysis/preview")) {
        state.previews++;
        if (state.hold && state.previews > 1) {
          await new Promise<void>((resolve) => { state.release = resolve; });
        }
      }
      if (request?.method === "POST" && request.path?.endsWith("/analysis")) {
        state.launches++;
        return { status: 400, body: { error: "模拟启动失败" } };
      }
      return original(command, args);
    };
    return state;
  });

  await repair.evaluate((button: HTMLButtonElement) => { button.click(); button.click(); });
  const authorization = page.getByRole("dialog", { name: "发送到云端前请确认" });
  await expect(authorization).toBeVisible();
  await authorization.getByRole("button", { name: "取消", exact: true }).click();
  await state.evaluate((s) => { s.hold = false; s.release(); });
  expect(await state.evaluate((s) => ({ previews: s.previews, launches: s.launches }))).toEqual({
    previews: 1, launches: 0,
  });
  await expect(authorization).toHaveCount(0);

  await repair.click();
  await authorization.getByRole("button", { name: "授权并开始", exact: true }).click();
  const error = page.getByRole("dialog", { name: "操作失败", exact: true });
  await expect(error).toContainText("模拟启动失败");
  await error.getByRole("button", { name: "知道了", exact: true }).click();
  await expect(authorization).toHaveCount(0);
  expect(await state.evaluate((s) => s.launches)).toBe(1);
});

test("创作设置只在保存后生效，手动修订严重矛盾不受自动修订策略影响", async ({ page }) => {
  await page.goto("/");
  const id = await page.evaluate(async () => {
    async function post(path: string, body: unknown) {
      const response = await fetch(path, { method: "POST", body: JSON.stringify(body) });
      if (!response.ok) throw new Error(await response.text());
      return response.json();
    }
    const { project } = await post("/api/projects/restore", {
      app: "novel-continuation", exportVersion: 2, project: { name: "设置验收" },
      continuationPlans: [{ id: "p", direction: "北行", status: "active", summary: "寻找向导" }],
      draftChapters: [{ id: "d", planId: "p", index: 1, title: "雪山", content: "大雪封山。" }],
      continuityIssues: [
        { draftId: "d", severity: "error", description: "时间矛盾", evidence: [] },
        { draftId: "d", severity: "warning", description: "用词重复", evidence: [] },
      ],
    });
    for (const name of ["模型甲", "模型乙"]) {
      await post("/api/model-profiles", {
        name, provider: "ollama", model: name, baseUrl: "http://127.0.0.1:11434/v1",
        isLocal: true, isDefault: name === "模型甲",
      });
    }
    return project.id as string;
  });
  await page.goto(`/#/projects/${id}/continuation`);
  const open = page.getByRole("button", { name: "打开创作设置" });
  await setFixedLength(page, 7);
  await open.click();
  const profile = page.getByLabel("选择模型档案");
  await expect(profile).toContainText("模型甲");
  await profile.click();
  await page.getByRole("option", { name: "模型乙" }).click();
  await page.getByLabel("指定续写章数").fill("12");
  await page.getByRole("button", { name: "取消", exact: true }).click();
  await open.click();
  await expect(profile).toContainText("模型甲");
  await expect(page.getByLabel("指定续写章数")).toHaveValue("7");
  await page.getByLabel("选择篇幅模式").click();
  await page.getByRole("option", { name: /按蓝图自然完结/ }).click();
  await page.getByRole("button", { name: "关闭创作设置" }).click();
  await open.click();
  await expect(page.getByLabel("指定续写章数")).toHaveValue("7");
  await profile.click();
  await page.getByRole("option", { name: "模型乙" }).click();
  await page.locator("#drawer-blueprint").fill("绕过雪山");
  await page.getByText(/高级护栏与字数设置/).click();
  await page.locator("#drawer-autofix").click();
  await page.getByRole("option", { name: "修订严重与警告" }).click();
  await page.getByRole("button", { name: "保存设置" }).click();
  await page.getByRole("button", { name: "知道了" }).click();
  await open.click();
  await expect(profile).toContainText("模型乙");
  await expect(page.locator("#drawer-blueprint")).toHaveValue("绕过雪山");
  await page.getByRole("button", { name: "关闭创作设置" }).click();
  await page.getByRole("tab", { name: /审查与记忆/ }).click();
  await expect(page.getByText("时间矛盾", { exact: true })).toBeVisible();
  await expect(page.getByText("用词重复", { exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: /全部提示 2/ }).click();
  await expect(page.getByText("用词重复", { exact: true })).toBeVisible();
  const preview = await page.evaluateHandle(() => {
    const original = window.fetch;
    const calls: unknown[] = [];
    window.fetch = async (input, init) => {
      if (String(input).endsWith("/analysis/preview")) {
        calls.push(JSON.parse(String(init?.body)));
        return Response.json({ error: "仅检查预览参数" }, { status: 400 });
      }
      return original(input, init);
    };
    return calls;
  });
  await page.getByRole("button", { name: /AI 修订严重矛盾（1）/ }).click();
  await expect.poll(() => preview.jsonValue()).toMatchObject([
    { taskType: "continuity-fix", payload: { severityFilter: "error_only" } },
  ]);
});

test("automatic progress keeps the workflow steps, rail, and results synchronized", async ({ page }) => {
  const outputs = [
    { chapters: [{ title: "启程", summary: "主角出发寻找同伴", beats: [], relatedThreads: [] }], arcStatus: "concluding", notes: "", conflicts: [] },
    { title: "启程", content: "主角沿着故乡的石板路向前走，远处的钟声在山间回荡。他记得临行前的约定，决定先找到旧日的同伴，再一同查明事情的经过。眼前的街巷安静如常，新的旅程从这里开始。".repeat(30) },
    { issues: [] }, { issues: [] }, { summary: "主角启程寻找同伴。", items: [] }, { title: "启程", content: "过短" }, { title: "启程", content: "仍然过短" },
  ];
  const releases: (() => void)[] = [];
  let requests = 0;
  const server = createServer((_request, response) => {
    const index = requests++;
    releases[index] = () => {
      if (response.writableEnded) return;
      response.writeHead(200, { "Content-Type": "application/json" });
      response.end(JSON.stringify({ choices: [{ message: { content: JSON.stringify(outputs[index]) } }] }));
    };
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    const address = server.address(); if (!address || typeof address === "string") throw new Error("Mock unavailable");
    await createProject(page, "进度同步验收");
    await page.evaluate(async (baseUrl) => {
      const id = location.hash.match(/projects\/([^/?]+)/)![1];
      async function post(path: string, body: unknown) {
        const response = await fetch(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
        if (!response.ok) throw new Error(await response.text()); return response.json();
      }
      await post(`/api/projects/${id}/memory`, { category: "character", title: "主角", content: "主角已归乡", status: "confirmed", citations: [] });
      await post(`/api/projects/${id}/plans`, { direction: "同步验证方向", summary: "主角出发寻找同伴", select: true });
      await post(`/api/projects/${id}/plans`, { direction: "其他方向", summary: "这个方向不能混入自动流程" });
      await post("/api/model-profiles", { name: "同步模型", provider: "ollama", model: "mock", baseUrl, isLocal: true });
    }, `http://127.0.0.1:${address.port}/v1`);
    await page.getByRole("link", { name: "续写创作", exact: true }).click();
    await page.getByRole("button", { name: "开始自动续写", exact: true }).first().click();
    const estimate = page.getByRole("dialog", { name: "确认启动分轮滚动续写" });
    await expect(estimate).toContainText(/本次预计共 \d+–\d+ 次/);
    await estimate.getByRole("button", { name: "取消" }).click();
    await setFixedLength(page, 1);
    await page.getByRole("button", { name: "开始自动续写", exact: true }).first().click();
    await page.getByRole("button", { name: "确认并开始续写", exact: true }).click();
    const top = page.getByRole("region", { name: "进度同步验收 · 自动续写进度", exact: true });
    const labels = ["生成章纲", "生成草稿", "批量轻量审查", "批量轻量审查", "批量记忆沉淀"];
    for (let index = 0; index < labels.length; index++) {
      await expect.poll(() => requests).toBe(index + 1);
      await expect(top.locator("[data-current-task]")).toHaveText(labels[index]);
      const step = [2, 3, 4, 4, 6][index];
      await expect(top).toContainText(`第 ${step} / 6 步`);
      await expect(page.getByRole("status").filter({ hasText: "第 1 轮" })).toContainText(`步骤 ${step} / 6`);
      if (index === 2) {
        await page.getByRole("button", { name: "暂停并保留进度" }).click();
        await expect(top).toHaveAttribute("data-status", "paused");
        releases[index]();
        await page.reload();
        await expect(top).toHaveAttribute("data-status", "paused");
        await expect(page.getByText(/自动续写已暂停，已保留 1 章进度/)).toBeVisible();
        await page.getByRole("button", { name: "断点续跑" }).click();
        await expect(top).toHaveAttribute("data-status", "running");
        continue;
      }
      if (index === 4) {
        await page.screenshot({ path: ".verify/workflow-progress-light.png", fullPage: true });
        await page.emulateMedia({ reducedMotion: "reduce" });
        await expect(top.locator(".workflow-progress-shimmer")).toHaveCSS("animation-name", "none");
        await page.getByRole("button", { name: "切换主题", exact: true }).click();
        await page.getByRole("menuitem", { name: "深色", exact: true }).click();
        await page.screenshot({ path: ".verify/workflow-progress-dark.png", fullPage: true });
      }
      releases[index]();
    }
    await expect(top.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "100", { timeout: 15_000 });
    await expect(top.locator(".workflow-progress-shimmer")).toHaveCount(0);
    await expect(top.getByRole("link", { name: "开始阅读", exact: true })).toBeVisible();
    await page.getByRole("tab", { name: /章纲规划/ }).click();
    await expect(page.getByText(/第 1 章 · 启程/)).toBeVisible();
    await page.getByRole("tab", { name: /正文草稿/ }).click();
    await page.getByRole("button", { name: "本章更多操作" }).click();
    await page.getByRole("menuitem", { name: "重新生成本章", exact: true }).click();
    await expect.poll(() => requests).toBe(6); releases[5]();
    await expect.poll(() => requests).toBe(7); releases[6]();
    await expect(page.getByRole("status").filter({ hasText: /未完成|不足|800/ }).first()).toBeVisible({ timeout: 15_000 });
    expect(requests).toBe(7);
  } finally { releases.forEach((release) => release()); server.close(); }
});

test("automatic continuation survives navigation, reminds once, and opens a reader with saved progress", async ({ page }) => {
  await page.addInitScript(() => {
    const state = window as unknown as { reminderTones: number };
    state.reminderTones = 0;
    const original = AudioContext.prototype.createOscillator;
    AudioContext.prototype.createOscillator = function () {
      const oscillator = original.call(this);
      const start = oscillator.start.bind(oscillator);
      oscillator.start = (...args: Parameters<OscillatorNode["start"]>) => { state.reminderTones += 1; start(...args); };
      return oscillator;
    };
  });
  const prose = "主角沿着故乡的石板路向前走，远处的钟声在山间回荡。他记得临行前的约定，决定先找到旧日的同伴，再一同查明事情的经过。";
  const outputs = [
    { title: "出发", content: Array(40).fill(prose).join("\n\n") },
    { title: "归来", content: Array(40).fill("同伴归来。" + prose).join("\n\n") },
    { issues: [] },
    { summary: "主角出发寻得同伴归来。", items: [{ category: "timeline", key: "reunion", title: "同伴重逢", content: "主角已与同伴重逢。" }] },
    { title: "余波", content: Array(40).fill("归来后两人再次启程。" + prose).join("\n\n") },
  ];
  let requests = 0;
  let releaseSecondDraft = () => {};
  const secondDraftReady = new Promise<void>((resolve) => { releaseSecondDraft = resolve; });
  const server = createServer((_request, response) => {
    const index = requests++;
    const respond = () => {
      response.writeHead(200, { "Content-Type": "application/json" });
      response.end(JSON.stringify({ choices: [{ message: { content: JSON.stringify(outputs[index]) } }], usage: { prompt_tokens: 100, completion_tokens: 50 } }));
    };
    if (index === 1) void secondDraftReady.then(respond);
    else setTimeout(respond, 500);
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    const address = server.address(); if (!address || typeof address === "string") throw new Error("mock missing");
    await createProject(page, "自动续写阅读验收");
    await page.evaluate(async (baseUrl) => {
      const id = location.hash.match(/projects\/([^/?]+)/)![1];
      async function post(path: string, body: unknown, method = "POST") {
        const response = await fetch(path, { method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
        if (!response.ok) throw new Error(await response.text()); return response.json();
      }
      await post(`/api/projects/${id}/memory`, { category: "character", key: "hero", title: "主角", content: "主角已归乡", status: "confirmed", citations: [] });
      const { plan } = await post(`/api/projects/${id}/plans`, { direction: "寻找旧日同伴", summary: "先出发，再与同伴归来" });
      await post(`/api/projects/${id}/plans/${plan.id}`, { outline: [{ title: "出发", summary: "主角出发", beats: [], relatedThreads: [] }, { title: "归来", summary: "同伴归来", beats: [], relatedThreads: [] }] }, "PATCH");
      await post("/api/model-profiles", { name: "自动续写模型", provider: "ollama", model: "mock", baseUrl, isLocal: true });
    }, `http://127.0.0.1:${address.port}/v1`);
    await page.getByRole("link", { name: "续写创作", exact: true }).click();
    await page.evaluate(() => {
      const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke: (command: string, args: {request?: {path: string}}) => Promise<unknown> } }).__TAURI_INTERNALS__;
      const original = internals.invoke; let failures = 0;
      internals.invoke = async (command, args) => {
        if (command === "api_request" && args.request?.path.endsWith("/ack") && failures++ < 2) return { status: 503, body: { error: "模拟通知记录暂时写入失败" } };
        return original(command, args);
      };
    });
    await setFixedLength(page, 2);
    await page.getByRole("button", { name: "开始自动续写", exact: true }).first().click();
    await page.getByRole("button", { name: "确认并开始续写", exact: true }).click();
    await expect.poll(() => requests).toBeGreaterThan(0);
    expect(await page.evaluate(() => (window as unknown as { reminderTones: number }).reminderTones)).toBe(0);
    await expect(page.getByRole("link", { name: "阅读", exact: true })).toHaveCount(0);
    await expect(page.getByRole("link", { name: "阅读已完成章节", exact: true })).toHaveCount(0);
    await expect.poll(() => requests).toBe(2);
    await page.getByRole("tab", { name: /正文草稿/ }).click();
    await expect(page.getByText(prose).first()).toBeVisible({ timeout: 10_000 });
    expect(requests).toBe(2);
    const projectId = await page.evaluate(() => location.hash.match(/projects\/([^/?]+)/)![1]);
    await page.getByRole("link", { name: "作品库", exact: true }).click();
    await expect(page.getByRole("heading", { name: "作品库", exact: true })).toBeVisible();
    await expect(page.getByRole("link", { name: "开始阅读", exact: true })).toHaveCount(0);
    releaseSecondDraft();
    await expect(page.locator("article")).toHaveCount(1, { timeout: 15_000 });
    await expect(page.getByText("生成时间：", { exact: false })).toBeVisible();
    await expect.poll(() => page.evaluate(() => (window as unknown as { reminderTones: number }).reminderTones)).toBe(2);
    expect(requests).toBe(4);
    await expect.poll(() => page.evaluate(async () => {
      const response = await fetch("/api/workflows");
      const data = await response.json();
      return data.workflows.find((w: {kind: string}) => w.kind === "continue")?.notified;
    })).toBe(1);
    expect(await page.evaluate(() => (window as unknown as { reminderTones: number }).reminderTones)).toBe(2);
    await expect(page.getByText("任务完成", { exact: true })).toBeVisible();
    await page.getByRole("button", { name: "查看 Token 用量", exact: true }).click();
    const usagePanel = page.getByRole("dialog", { name: "Token 用量详情" });
    await expect(usagePanel).toContainText("600");
    await expect(usagePanel).toContainText("400");
    await expect(usagePanel).toContainText("200");
    await page.getByLabel("筛选用量模型").selectOption("mock");
    await expect(usagePanel).toContainText("600");
    await page.screenshot({ path: ".verify/token-usage-actual.png", fullPage: true });
    await page.getByRole("button", { name: "关闭用量面板", exact: true }).click();
    await expect(page.getByText("任务完成", { exact: true })).toHaveCount(0, { timeout: 10_000 });
    await page.screenshot({ path: ".verify/works-library.png", fullPage: true });
    await page.locator("article").getByRole("link", { name: "开始阅读", exact: true }).click();
    await expect(page).toHaveURL(/#\/works\//);
    await expect(page.getByRole("heading", { name: "出发", exact: true })).toBeVisible();
    await page.getByLabel("阅读字号").fill("24");
    await page.getByLabel("阅读背景").selectOption("sepia");
    await page.getByLabel("小说正文").evaluate((element) => { element.scrollTop = 480; element.dispatchEvent(new Event("scroll")); });
    await page.getByRole("button", { name: "下一章", exact: true }).click();
    await expect(page.getByRole("heading", { name: "归来", exact: true })).toBeVisible();
    await expect.poll(() => page.getByLabel("小说正文").evaluate((element) => element.scrollTop)).toBe(0);
    await page.getByRole("button", { name: "上一章", exact: true }).click();
    await expect(page.getByRole("heading", { name: "出发", exact: true })).toBeVisible();
    await expect.poll(() => page.getByLabel("小说正文").evaluate((element) => element.scrollTop)).toBe(0);
    await page.getByRole("button", { name: "下一章", exact: true }).click();
    await page.getByLabel("小说正文").evaluate((element) => { element.scrollTop = 340; element.dispatchEvent(new Event("scroll")); });
    await page.getByRole("link", { name: "返回作品库", exact: true }).click();
    await page.locator("article").getByRole("link", { name: "开始阅读", exact: true }).click();
    await expect(page.getByRole("heading", { name: "归来", exact: true })).toBeVisible();
    await expect(page.getByLabel("阅读字号")).toHaveValue("24");
    await expect(page.getByLabel("阅读背景")).toHaveValue("sepia");
    await expect.poll(() => page.getByLabel("小说正文").evaluate((element) => element.scrollTop)).toBe(340);
    expect(await page.evaluate(() => (window as unknown as { reminderTones: number }).reminderTones)).toBe(2);
    await page.reload();
    await expect(page.getByText("任务完成", { exact: true })).toHaveCount(0);
    await expect(page.getByRole("heading", { name: "归来", exact: true })).toBeVisible();
    expect(await page.evaluate(() => (window as unknown as { reminderTones: number }).reminderTones)).toBe(0);
    await expect(page.getByRole("button", { name: "编辑本章", exact: true })).toHaveCount(0);
    await page.getByLabel("阅读背景").selectOption("dark");
    await page.screenshot({ path: ".verify/work-reader.png", fullPage: true });
    await page.getByRole("button", { name: "导出全文", exact: true }).click();
    const exports = await page.evaluate(async () => (window as unknown as { readNativeExports: () => Promise<{fileName:string;text:string}[]> }).readNativeExports());
    expect(exports.at(-1)?.text).toContain("第2章 归来");
    await page.goto(`/#/projects/${projectId}/read`);
    await expect(page).toHaveURL(/#\/works$/);
    await expect(page.locator("article")).toHaveCount(1);
    const workLink = await page.locator("article").getByRole("link", { name: "开始阅读", exact: true }).getAttribute("href");
    await page.locator("article").getByRole("button", { name: "一键并入原作", exact: true }).click();
    await expect(page.getByRole("alertdialog")).toContainText("确认并入原作");
    await page.getByRole("button", { name: "取消", exact: true }).click();
    expect(await page.evaluate(async (id) => (await (await fetch(`/api/projects/${id}/chapters`)).json()).chapters.length, projectId)).toBe(0);
    await page.locator("article").getByRole("button", { name: "一键并入原作", exact: true }).click();
    await page.getByRole("button", { name: "确认并入", exact: true }).click();
    await expect(page.getByRole("dialog")).toContainText("2 条记忆已加入故事记忆");
    await page.getByRole("button", { name: "知道了", exact: true }).click();
    await expect(page.locator("article").getByRole("button", { name: "已并入原作", exact: true })).toBeDisabled();
    await page.goto(`/#/projects/${projectId}`);
    await expect(page.getByRole("heading", { name: "第1章 出发", exact: true })).toBeVisible();
    await page.getByRole("link", { name: "故事记忆", exact: true }).click();
    await page.getByRole("button", { name: /^全部（含索引）/ }).click();
    await page.getByRole("button", { name: "原著记忆", exact: true }).click();
    await expect(page.getByText("主角已与同伴重逢。", { exact: true })).toBeVisible();
    await page.evaluate(async (id) => {
      const path = `/api/projects/${id}/plans`;
      const { plans: [plan] } = await (await fetch(path)).json();
      const response = await fetch(`${path}/${plan.id}`, { method: "PATCH", body: JSON.stringify({
        outline: [...plan.outline, { title: "余波", summary: "两人再次启程", beats: [], relatedThreads: [] }],
      }) });
      if (!response.ok) throw new Error(await response.text());
    }, projectId);
    await page.getByRole("link", { name: "续写创作", exact: true }).click();
    await page.getByRole("tab", { name: /正文草稿/ }).click();
    await expect(page.getByRole("tab", { name: /章纲规划 3章/ })).toBeVisible();
    await page.getByRole("button", { name: "补写剩余 1 章" }).click();
    await expect(page.getByRole("button", { name: /第 3 章 · 余波/ })).toBeVisible({ timeout: 15_000 });
    await page.getByRole("button", { name: "保存新增章节" }).click();
    await expect(page.getByRole("dialog")).toContainText("已保存 1 章到作品库");
    await page.getByRole("button", { name: "知道了", exact: true }).click();
    await page.getByRole("link", { name: "打开作品", exact: true }).click();
    await expect(page).toHaveURL(new RegExp(workLink! + "$"));
    await expect(page.getByRole("heading", { name: "归来", exact: true })).toBeVisible();
    await expect.poll(() => page.getByLabel("小说正文").evaluate((element) => element.scrollTop)).toBe(340);
    await page.getByRole("link", { name: "返回作品库", exact: true }).click();
    await expect(page.locator("article")).toHaveCount(1);
    await expect(page.getByText("已并入 2 章 · 待并入 1 章")).toBeVisible();
    await page.getByRole("button", { name: "并入新增章节", exact: true }).click();
    await expect(page.getByRole("alertdialog")).toContainText("第 3 章（共 1 章）");
    await page.getByRole("button", { name: "确认并入", exact: true }).click();
    await expect(page.getByRole("dialog")).toContainText("已将 1 章正文并入");
    await page.getByRole("button", { name: "知道了", exact: true }).click();
    await expect(page.getByRole("button", { name: "已并入原作", exact: true })).toBeDisabled();
    expect(await page.evaluate(async (id) => (await (await fetch(`/api/projects/${id}/chapters`)).json()).chapters.map((item: { normalizedIndex: number }) => item.normalizedIndex), projectId)).toEqual([1, 2, 3]);
  } finally { releaseSecondDraft(); server.close(); }
});

test("memory entries scroll inside a pane aligned with the category card", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 960 });
  await createProject(page, "记忆滚动验收");
  const projectId = await page.evaluate(() => location.hash.match(/projects\/([^/?]+)/)![1]);
  const targetId = await page.evaluate(async (id) => {
    let target = "";
    for (let i = 0; i < 48; i++) {
      const response = await fetch(`/api/projects/${id}/memory`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ category: i % 2 ? "character" : "story-bible", key: `scroll-${i}`, title: `条目 ${i}`, content: "记忆条目保留原来的卡片样式，在分类栏右侧的固定区域内滚动。".repeat(3), status: "confirmed", citations: [] }) });
      if (!response.ok) throw new Error(await response.text());
      const data = await response.json(); if (i === 0) target = data.entry.id;
    }
    return target;
  }, projectId);
  await page.getByRole("link", { name: "故事记忆", exact: true }).click();
  const category = page.getByLabel("记忆分类", { exact: true }).locator("div").first();
  const pane = page.getByRole("region", { name: "记忆条目区域", exact: true });
  const list = page.getByRole("region", { name: "记忆条目列表", exact: true });
  const search = page.getByLabel("搜索记忆条目", { exact: true });
  async function aligned() {
    const left = await category.boundingBox(); const right = await pane.boundingBox();
    expect(left).not.toBeNull(); expect(right).not.toBeNull();
    expect(Math.abs(left!.y - right!.y)).toBeLessThan(1);
    expect(Math.abs(left!.y + left!.height - right!.y - right!.height)).toBeLessThan(1);
  }
  async function fillsWindow() {
    await expect.poll(async () => {
      const box = await pane.boundingBox();
      return Math.round(page.viewportSize()!.height - box!.y - box!.height);
    }).toBe(24);
  }
  await expect(list.locator("li")).toHaveCount(48);
  await aligned();
  await fillsWindow();
  const top = await search.evaluate((el) => el.getBoundingClientRect().top);
  const pageY = await page.evaluate(() => window.scrollY);
  await list.hover(); await page.mouse.wheel(0, 600);
  await expect.poll(() => list.evaluate((el) => el.scrollTop)).toBeGreaterThan(300);
  expect(await search.evaluate((el) => el.getBoundingClientRect().top)).toBe(top);
  await expect(page.getByRole("button", { name: "新建条目", exact: true })).toBeInViewport();
  await list.evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await page.mouse.wheel(0, 600);
  expect(await page.evaluate(() => window.scrollY)).toBe(pageY);
  const entry = list.getByRole("button", { name: /^条目 23 / });
  await entry.scrollIntoViewIfNeeded();
  const position = await list.evaluate((el) => el.scrollTop);
  await entry.click();
  await page.locator("#mem-content").fill("已编辑的记忆，列表滚动位置保持不变。");
  await page.getByRole("button", { name: "保存新版本", exact: true }).click();
  await page.getByRole("button", { name: "知道了", exact: true }).click();
  await expect(list.locator("li")).toHaveCount(48);
  expect(await list.evaluate((el) => el.scrollTop)).toBe(position);
  await page.screenshot({ path: ".verify/memory-aligned-actual.png" });
  await search.fill("找不到的条目");
  await expect(list).toContainText("没有匹配的记忆条目");
  await aligned();
  await search.fill("");
  await expect(list.locator("li")).toHaveCount(48);
  await page.getByRole("button", { name: "人物档案 24", exact: true }).click();
  await expect(list.locator("li")).toHaveCount(24);
  expect(await list.evaluate((el) => el.scrollTop)).toBe(0);
  await aligned();
  await page.setViewportSize({ width: 860, height: 900 });
  await aligned();
  await fillsWindow();
  await page.setViewportSize({ width: 860, height: 600 });
  await fillsWindow();
  await aligned();
  expect(await list.evaluate((el) => el.clientHeight)).toBeGreaterThan(120);
  await category.getByRole("button").last().focus();
  expect(await category.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  expect(await page.evaluate(() => window.scrollY)).toBe(0);
  await page.setViewportSize({ width: 860, height: 900 });
  await fillsWindow();
  await page.getByRole("button", { name: "切换主题", exact: true }).click();
  await page.getByRole("menuitem", { name: "深色", exact: true }).click();
  await expect(page.getByRole("menu")).toHaveCount(0);
  await page.screenshot({ path: ".verify/memory-aligned-narrow-dark.png" });
  await page.goto("/#/works");
  await expect(page.getByRole("heading", { name: "作品库", exact: true })).toBeVisible();
  await page.goto(`/#/projects/${projectId}/memory?entry=${targetId}`);
  await expect(list.locator(`[data-entry-id="${targetId}"]`)).toBeInViewport();
  expect(await page.evaluate(() => window.scrollY)).toBe(0);
  await aligned();
});


test("continued chapter names use source numbers once in reader, exports and original", async ({ page }) => {
  const prose = "主角走出门外，沿着石阶下山。他记得同伴的叮嘱，先在山口寻找银纹留下的痕迹，再去旧城打听消息。";
  const outputs = [
    { chapters: [{ title: "第六章门外", summary: "走出门外寻找线索", beats: [], relatedThreads: [] }], notes: "", conflicts: [] },
    { title: "第6章 第六章门外", content: Array(45).fill(prose).join("\n\n") },
    { issues: [] }, { items: [] },
  ];
  let requests = 0;
  const server = createServer((_request, response) => {
    response.writeHead(200, { "Content-Type": "application/json" });
    response.end(JSON.stringify({ choices: [{ message: { content: JSON.stringify(outputs[requests++]) } }], usage: { prompt_tokens: 100, completion_tokens: 50 } }));
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    const address = server.address(); if (!address || typeof address === "string") throw new Error("mock missing");
    await createProject(page, "章名去重验收");
    const setup = await page.evaluate(async (baseUrl) => {
      const project = location.hash.match(/projects\/([^/?]+)/)![1];
      async function post(path: string, body: unknown) {
        const response = await fetch(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
        if (!response.ok) throw new Error(await response.text()); return response.json();
      }
      const content = "原作第五章银纹的正文。";
      const bytes = btoa(String.fromCharCode(...new TextEncoder().encode(content)));
      await post(`/api/projects/${project}/import`, { fileName: "原作.txt", format: "txt", encoding: "UTF-8", bytes, warnings: [], chapters: [{ volumeNumber: null, volumeTitle: null, rawTitle: "第五章 银纹", normalizedIndex: 5, content, startOffset: 0, endOffset: content.length, confidence: 1, flags: [] }] });
      await post(`/api/projects/${project}/memory`, { category: "chapter-note", content: "主角即将出门", status: "inferred", citations: [] });
      const { plan } = await post(`/api/projects/${project}/plans`, { direction: "走出门外", summary: "接续原作" });
      const { profile } = await post("/api/model-profiles", { name: "章名验收模型", provider: "ollama", model: "mock", baseUrl, isLocal: true });
      const workflow = await post(`/api/projects/${project}/workflows`, { kind: "continue", profileId: profile.id, planId: plan.id, outlineMode: "auto" });
      return { project, workflow: workflow.workflowId };
    }, `http://127.0.0.1:${address.port}/v1`);
    await expect.poll(() => page.evaluate(async () => (await (await fetch("/api/works")).json()).works.length)).toBe(1);
    await page.getByRole("link", { name: "作品库", exact: true }).click();
    await page.getByRole("link", { name: "开始阅读", exact: true }).click();
    const directory = page.getByRole("navigation", { name: "续写章节目录" });
    await expect(directory.getByRole("button", { name: "第 6 章 · 门外", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "门外", exact: true })).toBeVisible();
    await expect(directory).not.toContainText("第六章");
    await page.getByRole("button", { name: "导出全文", exact: true }).click();
    const exports = await page.evaluate(async () => (window as unknown as { readNativeExports: () => Promise<{ text: string }[]> }).readNativeExports());
    expect(exports.at(-1)?.text).toContain("第6章 门外");
    expect(exports.at(-1)?.text).not.toContain("第六章");
    await page.getByRole("button", { name: "一键并入原作", exact: true }).click();
    await page.getByRole("button", { name: "确认并入", exact: true }).click();
    await page.getByRole("button", { name: "知道了", exact: true }).click();
    await page.reload();
    await expect(directory.getByRole("button", { name: "第 6 章 · 门外", exact: true })).toBeVisible();
    await page.screenshot({ path: ".verify/chapter-titles-reader.png", fullPage: true });
    await page.goto(`/#/projects/${setup.project}`);
    await expect(page.getByRole("button", { name: /第6章 门外/ })).toBeVisible();
    await page.getByRole("button", { name: /第6章 门外/ }).click();
    await expect(page.getByRole("heading", { name: "第6章 门外", exact: true })).toBeVisible();
    expect(requests).toBe(4);
  } finally { server.close(); }
});

test("a work can be forked from the library and opened as an independent project", async ({ page }) => {
  const prose = "林舟循着密信沿江而下，记住渡口方位后，在岸边寻到了等待已久的同伴。";
  const outputs = [
    { chapters: [{ title: "江南渡口", summary: "林舟与同伴会合", beats: [], relatedThreads: [] }], notes: "", conflicts: [] },
    { title: "江南渡口", content: Array(70).fill(prose).join("\n\n") },
    { issues: [] },
    { items: [{ category: "character", key: "ferryman", title: "渡口同伴", content: "渡口同伴记得江南水路。" }] },
  ];
  let requests = 0;
  const server = createServer((_request, response) => {
    response.writeHead(200, { "Content-Type": "application/json" });
    response.end(JSON.stringify({ choices: [{ message: { content: JSON.stringify(outputs[requests++]) } }] }));
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    const address = server.address();
    if (!address || typeof address === "string") throw new Error("Mock model address unavailable");
    await createProject(page, "分卷原作");
    const project = await page.evaluate(async (baseUrl) => {
      const projectId = location.hash.match(/projects\/([^/?]+)/)![1];
      const root = `/api/projects/${projectId}`;
      async function write(path: string, body: unknown, method = "POST") {
        const response = await fetch(path, {
          method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body),
        });
        if (!response.ok) throw new Error(await response.text());
        return response.json();
      }
      const titles = ["第一章 青山", "第二章 密信", "第一章 启程", "第二章 封侯"];
      const contents = ["林舟在青山习剑。", "林舟收到渡口密信。", "林舟决定连夜启程。", "林舟在京城封侯。"];
      const bytes = btoa(String.fromCharCode(...new TextEncoder().encode(contents.join("\n"))));
      let offset = 0;
      await write(`${root}/import`, {
        fileName: "分卷原作.txt", format: "txt", encoding: "UTF-8", bytes, warnings: [],
        chapters: titles.map((rawTitle, index) => {
          const content = contents[index];
          const chapter = {
            volumeNumber: index < 2 ? 1 : 2, volumeTitle: index < 2 ? "第一卷" : "第二卷",
            rawTitle, normalizedIndex: index % 2 + 1, content,
            startOffset: offset, endOffset: offset + content.length, confidence: 1, flags: [],
          };
          offset = chapter.endOffset + 1;
          return chapter;
        }),
      });
      const { chapters } = await (await fetch(`${root}/chapters`)).json();
      const cite = (index: number) => ({
        chapterId: chapters[index].id, startOffset: 0, endOffset: contents[index].length,
        excerpt: contents[index],
      });
      await write(`${root}/memory`, {
        category: "character", key: "linzhou", title: "林舟", content: "林舟在青山习剑。",
        status: "confirmed", citations: [cite(0)],
      });
      await write(`${root}/memory`, {
        category: "timeline", key: "mixed", title: "后文封侯", content: "青山习剑之后，林舟获封侯爵。",
        status: "confirmed", citations: [cite(0), cite(3)],
      });
      await write("/api/settings/automation", { autoAccept: false }, "PATCH");
      await write(`${root}/creation`, { startChapterId: chapters[2].id, branchMode: "free" }, "PATCH");
      // 从备份载入旧方向，普通新建请求已统一使用末章。
      const backup = JSON.parse((await (await fetch(`${root}/export?format=json`)).json()).text);
      backup.continuationPlans = [{ id: "legacy", direction: "江南分支", summary: "林舟改道江南",
        startChapterId: chapters[2].id, startChapterNumber: 3, firstChapterNumber: 4, branchMode: "free" }];
      const restored = await write("/api/projects/restore", backup);
      const legacyRoot = `/api/projects/${restored.project.id}`;
      const [plan] = (await (await fetch(`${legacyRoot}/plans`)).json()).plans;
      const { profile } = await write("/api/model-profiles", { name: "派生验收模型", provider: "ollama", model: "mock", baseUrl, isLocal: true });
      await write(`${legacyRoot}/workflows`, { kind: "continue", profileId: profile.id, planId: plan.id, outlineMode: "auto" });
      return projectId;
    }, `http://127.0.0.1:${address.port}/v1`);

    await expect.poll(() => page.evaluate(async () => (await (await fetch("/api/works")).json()).works.length)).toBe(1);
    await page.getByRole("link", { name: "作品库", exact: true }).click();
    const work = page.locator("article").filter({ hasText: "江南分支" });
    await work.getByRole("button", { name: "合并为新项目", exact: true }).click();
    const confirm = page.getByRole("alertdialog");
    await confirm.getByLabel("新项目名称").fill("独立江南分支");
    await confirm.getByRole("button", { name: "确认创建新项目", exact: true }).click();
    await page.getByRole("button", { name: "知道了", exact: true }).click();
    await work.getByRole("link", { name: "打开新项目", exact: true }).click();
    await expect(page.getByRole("heading", { name: "独立江南分支", exact: true })).toBeVisible();
    expect(page.url()).not.toContain(project);
    await expect(page.getByRole("button", { name: /第4章 江南渡口/ })).toBeVisible();
    await expect(page.getByRole("button", { name: /第二章 封侯/ })).toHaveCount(0);

    await page.getByRole("link", { name: "故事记忆", exact: true }).click();
    await expect(page.getByText("林舟在青山习剑。", { exact: true })).toBeVisible();
    await expect(page.getByText("获封侯爵", { exact: false })).toHaveCount(0);
    await expect(page.getByText("渡口同伴记得江南水路。", { exact: true })).toHaveCount(0);
    await page.getByRole("tab", { name: /^待处理提案/ }).click();
    await expect(page.getByText("渡口同伴记得江南水路。", { exact: true })).toBeVisible();

    await page.goto(`/#/projects/${project}`);
    await expect(page.getByRole("heading", { name: "分卷原作", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: /第二章 封侯/ })).toBeVisible();
    await expect(page.getByRole("button", { name: /江南渡口/ })).toHaveCount(0);
    expect(requests).toBe(4);
  } finally {
    server.close();
  }
});
