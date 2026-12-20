import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { Link, useRevalidator } from "react-router-dom";
import { api } from "./bridge";
import { notify } from "@/components/operation-prompt";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { CloudAuthorizeDialog } from "@/components/projects/cloud-authorize-dialog";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import type { ProfileView } from "@/lib/ai/profiles";
import type { RunPreview } from "@/lib/ai/preview";
import type { AutoContinueOptions, WorkflowEstimate } from "@/lib/continuation-view";
import { taskLabels as labels, type Workflow } from "./workflow-progress";
import { WorkflowProgressCard } from "./workflow-progress-card";

type Settings = { autoAccept: boolean; autoSynthesis: boolean };
type AnalysisSettings = {
  modelProfileId: string | null;
  batchSize: number;
  concurrency: number;
  skipAnalyzed: boolean;
  onDemandUnderstanding: boolean;
  onDemandMaxCalls: number;
  onDemandMaxChars: number;
};
const Context = createContext<Workflow[]>([]);
export const useWorkflows = () => useContext(Context);
let audio: AudioContext | undefined;
function unlockAudio() {
  try { audio ??= new AudioContext(); if (audio.state === "suspended") void audio.resume().catch(() => {}); } catch { /* Text feedback stays available. */ }
}
export function completionSound() {
  if (!audio || audio.state !== "running") return;
  const time = audio.currentTime;
  for (const [offset, frequency] of [[0, 1318.5], [0.09, 1760]]) {
    const tone = audio.createOscillator(); const gain = audio.createGain();
    tone.type = "sine"; tone.frequency.value = frequency;
    gain.gain.setValueAtTime(0, time + offset);
    gain.gain.linearRampToValueAtTime(0.12, time + offset + 0.005);
    gain.gain.exponentialRampToValueAtTime(0.001, time + offset + 0.25);
    tone.connect(gain); gain.connect(audio.destination); tone.start(time + offset); tone.stop(time + offset + 0.27);
    tone.onended = () => { tone.disconnect(); gain.disconnect(); };
  }
}
function terminal(w: Workflow) { return ["done", "failed", "stalled"].includes(w.status); }
function message(w: Workflow) {
  if (w.status === "paused") {
    if (w.pauseReason === "unresolved_conflict") {
      return `发现 ${w.conflictDetails?.length ?? 1} 处未解决的实质冲突，已暂停等待处理`;
    }
    return "任务已暂停，进度已保留";
  }
  if (w.status === "stalled") return "任务已中断，可继续未完成部分";
  if (w.status === "failed") return w.error || w.run?.error || "任务未能完成，请处理后继续";
  if (w.kind === "continue") {
    if (w.stopReason === "safety_cap") {
      return `本轮已达单次安全上限（${w.maxChaptersPerRun ?? 30} 章）并保存断点，点击「继续续写」可无缝接上`;
    }
    if (w.stopReason === "concluded" || w.arcStatus === "concluding") {
      return "本篇已通过全篇通查并自动完结，已保存到作品库";
    }
    return "续写完成，已自动检查修订、更新记忆与篇章进度并保存到作品库";
  }
  if (w.kind === "understand") return "理解分析完成；冲突及待审阅记忆可在故事记忆中查看";
  return w.currentTask === "direction" ? "候选方向已生成，请选择续写方向" : `${labels[w.currentTask ?? ""] ?? "任务"}完成`;
}
export function AutomationProvider({ children }: { children: ReactNode }) {
  const [workflows, setWorkflows] = useState<Workflow[]>([]);
  const [error, setError] = useState("");
  const [notices, setNotices] = useState<Workflow[]>([]);
  const [dismissed, setDismissed] = useState<string[]>([]);
  const [completed, setCompleted] = useState<Record<string, number>>({});
  const seen = useRef(new Set<string>());
  const lastSnapshot = useRef("");
  const lastPublishedRounds = useRef("");
  const initialized = useRef(false);
  const revalidator = useRevalidator();
  const refresh = useRef(revalidator.revalidate); refresh.current = revalidator.revalidate;
  useEffect(() => {
    document.addEventListener("pointerdown", unlockAudio);
    document.addEventListener("keydown", unlockAudio);
    return () => { document.removeEventListener("pointerdown", unlockAudio); document.removeEventListener("keydown", unlockAudio); };
  }, []);
  useEffect(() => {
    let active = true; let timer: ReturnType<typeof setTimeout>;
    async function tick() {
      try {
        const { workflows: rows } = await api<{ workflows: Workflow[] }>("/api/workflows");
        if (!active) return;
        const snapshot = JSON.stringify(rows);
        if (snapshot !== lastSnapshot.current) {
          lastSnapshot.current = snapshot;
          setWorkflows(rows);
        }
        setError("");
        const publishedRounds = JSON.stringify(rows.filter((row) => row.kind === "continue" && row.workId)
          .map((row) => [row.id, row.workId, row.round]));
        let sound = false;
        let changed = initialized.current && publishedRounds !== lastPublishedRounds.current;
        lastPublishedRounds.current = publishedRounds;
        for (const row of rows) {
          const key = `${row.id}:${row.status}:${row.updatedAt ?? row.run?.finishedAt ?? ""}`;
          if (terminal(row) && !row.notified && !seen.current.has(key)) {
            seen.current.add(key);
            if (initialized.current) { sound ||= row.sound; changed = true; if (row.status === "done") setCompleted((old) => ({ ...old, [row.id]: Date.now() + 8000 })); if (row.kind === "single") setNotices((old) => [row, ...old.filter((w) => w.id !== row.id)]); }
          }
          // Retry persistence independently; a failed acknowledgement must not replay the sound.
          if (terminal(row) && !row.notified) void api(`/api/workflows/${row.id}/ack`, "POST").catch(() => {});
        }
        initialized.current = true;
        if (sound) completionSound();
        if (changed) void refresh.current();
      } catch (e) { if (active) setError(String(e)); }
      if (active) timer = setTimeout(() => void tick(), 1500);
    }
    void tick();
    return () => { active = false; clearTimeout(timer); };
  }, []);
  useEffect(() => {
    const deadlines = Object.values(completed);
    if (!deadlines.length) return;
    const timer = setTimeout(() => {
      const expired = Object.keys(completed).filter((id) => completed[id] <= Date.now());
      setCompleted((old) => Object.fromEntries(Object.entries(old).filter(([id]) => !expired.includes(id))));
      setNotices((old) => old.filter((w) => w.status !== "done" || !expired.includes(w.id)));
    }, Math.max(0, Math.min(...deadlines) - Date.now()));
    return () => clearTimeout(timer);
  }, [completed]);
  const visible = workflows.filter((w) => w.kind !== "single" && (w.status !== "done" || Boolean(completed[w.id])) && w.status !== "canceled" && !dismissed.includes(`${w.id}:${w.status}:${w.updatedAt}`)).slice(0, 3);
  const single = notices;
  async function action(w: Workflow, verb: "cancel" | "resume") {
    try { await api(`/api/workflows/${w.id}/${verb}`, "POST"); setError(""); }
    catch (e) { setError(String(e)); }
  }
  return <Context.Provider value={workflows}>
    {(visible.length > 0 || single.length > 0 || error) && <div className="mx-auto w-full max-w-7xl space-y-2 px-6 pt-4" aria-live="polite">
      {error && <p role="alert" className="text-sm text-destructive">任务状态暂不可用：{error}</p>}
      {[...visible, ...single].map((w) => <WorkflowProgressCard key={w.id} workflow={w} message={message(w)}>
          {w.workId && <Button asChild variant="outline" size="sm"><Link to={`/works/${w.workId}`}>开始阅读</Link></Button>}
          {w.kind !== "single" && w.status === "running" && <Button variant="outline" size="sm" onClick={() => void action(w, "cancel")}>停止后续任务</Button>}
          {w.kind !== "single" && ["paused", "failed", "stalled"].includes(w.status) && <><Button size="sm" onClick={() => void action(w, "resume")}>继续未完成部分</Button><Button variant="outline" size="sm" onClick={() => void action(w, "cancel")}>结束此流程</Button></>}
          {terminal(w) && <Button variant="ghost" size="sm" onClick={() => { setDismissed((old) => [...old, `${w.id}:${w.status}:${w.updatedAt}`]); setNotices((old) => old.filter((n) => n.id !== w.id)); }}>收起提醒</Button>}
          {terminal(w) && <Button asChild variant="ghost" size="sm"><Link to={`/projects/${w.projectId}/${w.kind === "understand" || ["chapter-extract","range-understanding","targeted-understanding","book-synthesis","style-sample"].includes(w.currentTask ?? "") ? "memory" : "continuation"}`}>查看结果</Link></Button>}
      </WorkflowProgressCard>)}
    </div>}
    {children}
  </Context.Provider>;
}
export function AutomationSettings() {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [analysis, setAnalysis] = useState<AnalysisSettings | null>(null);
  const [profiles, setProfiles] = useState<ProfileView[]>([]);
  const [busy, setBusy] = useState(false); const [error, setError] = useState("");
  useEffect(() => {
    let active = true;
    void Promise.all([
      api<Settings>("/api/settings/automation"),
      api<AnalysisSettings>("/api/settings/analysis"),
      api<{ profiles: ProfileView[] }>("/api/model-profiles"),
    ]).then(([s, a, p]) => {
      if (!active) return;
      setSettings(s);
      setAnalysis(a);
      setProfiles(p.profiles);
    }).catch((e) => { if (active) setError(String(e)); });
    return () => { active = false; };
  }, []);
  async function change(field: keyof Settings, value: boolean) {
    if (!settings) return;
    const previous = settings;
    setSettings({ ...settings, [field]: value });
    setBusy(true);
    try { setSettings(await api<Settings>("/api/settings/automation", "PATCH", { [field]: value })); setError(""); }
    catch (e) { setSettings(previous); setError(String(e)); } finally { setBusy(false); }
  }
  async function changeAnalysis(patch: Partial<AnalysisSettings>) {
    if (!analysis) return;
    const previous = analysis;
    setAnalysis({ ...analysis, ...patch });
    setBusy(true);
    try { setAnalysis(await api<AnalysisSettings>("/api/settings/analysis", "PATCH", patch)); setError(""); }
    catch (e) { setAnalysis(previous); setError(String(e)); } finally { setBusy(false); }
  }
  function changeNumber(
    field: "batchSize" | "concurrency" | "onDemandMaxCalls" | "onDemandMaxChars",
    raw: string,
    min: number,
    max: number,
  ) {
    const value = Number(raw);
    if (!Number.isInteger(value) || value < min || value > max) {
      setError(
        field === "batchSize"
          ? "每批章节数需在 1 到 8 之间。"
          : field === "concurrency"
            ? "并发请求数需在 1 到 4 之间。"
            : field === "onDemandMaxCalls"
              ? "按需补充次数上限需在 1 到 3 之间。"
              : "按需补充字符预算需在 2000 到 14000 之间。",
      );
      return;
    }
    void changeAnalysis({ [field]: value });
  }
  return <Card className="mb-4"><CardContent className="space-y-3 pt-5">
    <h2 className="font-medium">自动化配置</h2>
    <div className="flex flex-wrap gap-x-8 gap-y-3">
      {([["autoAccept","自动采纳无冲突记忆（含原著提取与续写新记忆）"],["autoSynthesis","分析后自动统合全书"]] as const).map(([field,label]) => <label key={field} className="flex min-h-11 cursor-pointer items-center gap-2 text-sm"><input type="checkbox" checked={settings?.[field] ?? false} disabled={!settings || busy} onChange={(e) => void change(field,e.target.checked)} />{label}</label>)}
    </div>
    <p className="text-xs text-muted-foreground">配置自动保存，对所有项目的新任务生效。人工修改冲突留待处理。</p>
    <div className="border-t pt-3">
      <h2 className="font-medium">分析效率配置</h2>
      <div className="mt-3 grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
        <div className="space-y-1.5">
          <Label htmlFor="analysis-profile">分析模型档案</Label>
          <Select
            value={analysis?.modelProfileId ?? "task"}
            disabled={!analysis || busy}
            onValueChange={(value) => void changeAnalysis({ modelProfileId: value === "task" ? null : value })}
          >
            <SelectTrigger id="analysis-profile" className="w-full min-w-0 max-w-full overflow-hidden"><SelectValue placeholder="跟随任务所选" /></SelectTrigger>
            <SelectContent>
              <SelectItem value="task">跟随任务所选</SelectItem>
              {profiles.map((p) => <SelectItem key={p.id} value={p.id}>{p.name}（{p.model}）</SelectItem>)}
            </SelectContent>
          </Select>
        </div>
        <div className="space-y-1.5">
          <Label htmlFor="analysis-batch">每批章节数（1–8）</Label>
          <Input
            id="analysis-batch"
            type="number"
            min={1}
            max={8}
            value={analysis?.batchSize ?? ""}
            disabled={!analysis || busy}
            onChange={(e) => changeNumber("batchSize", e.target.value, 1, 8)}
          />
        </div>
        <div className="space-y-1.5">
          <Label htmlFor="analysis-concurrency">并发请求数（1–4）</Label>
          <Input
            id="analysis-concurrency"
            type="number"
            min={1}
            max={4}
            value={analysis?.concurrency ?? ""}
            disabled={!analysis || busy}
            onChange={(e) => changeNumber("concurrency", e.target.value, 1, 4)}
          />
        </div>
        <label className="flex min-h-11 cursor-pointer items-center gap-2 self-end text-sm">
          <input
            type="checkbox"
            checked={analysis?.skipAnalyzed ?? true}
            disabled={!analysis || busy}
            onChange={(e) => void changeAnalysis({ skipAnalyzed: e.target.checked })}
          />
          跳过已分析章节
        </label>
      </div>
      <p className="mt-2 text-xs text-muted-foreground">逐章抽取会按每批章节数合并发送并跳过已分析章节；单独发起的统合与其他任务不受批次配置影响。修改在下一个任务生效。</p>
      <div className="mt-3 space-y-3 border-t pt-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <label className="flex min-h-9 cursor-pointer items-center gap-2 text-sm font-medium">
            <input
              type="checkbox"
              checked={analysis?.onDemandUnderstanding ?? false}
              disabled={!analysis || busy}
              onChange={(e) => void changeAnalysis({ onDemandUnderstanding: e.target.checked })}
            />
            允许创作中按需补充理解（默认关闭）
          </label>
          <span className="text-xs text-muted-foreground">仅在起点前记忆不足时触发，额外调用计入用量台账</span>
        </div>
        {analysis?.onDemandUnderstanding && (
          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <Label htmlFor="ondemand-max-calls">单次任务补充次数上限（1–3）</Label>
              <Input
                id="ondemand-max-calls"
                type="number"
                min={1}
                max={3}
                value={analysis.onDemandMaxCalls}
                disabled={busy}
                onChange={(e) => changeNumber("onDemandMaxCalls", e.target.value, 1, 3)}
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="ondemand-max-chars">补充检索字符预算（2000–14000）</Label>
              <Input
                id="ondemand-max-chars"
                type="number"
                min={2000}
                max={14000}
                step={1000}
                value={analysis.onDemandMaxChars}
                disabled={busy}
                onChange={(e) => changeNumber("onDemandMaxChars", e.target.value, 2000, 14000)}
              />
            </div>
          </div>
        )}
        <p className="text-xs text-muted-foreground">开启后，当方向、章纲或草稿生成缺少起点前事实时，系统会自动检索起点前相关原著片段并生成待审阅原著提案，不覆盖人工已修改条目。</p>
      </div>
    </div>
    {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
  </CardContent></Card>;
}
function buildLocalEstimate(args: AutoContinueOptions): WorkflowEstimate {
  const perRound = Math.max(1, Math.min(10, args.chaptersPerRound ?? 4));
  const maxCap = args.maxChaptersPerRun ?? 30;
  const target = args.lengthMode === "fixed" ? Math.max(1, args.targetChapters ?? perRound) : null;
  const chapters = target ?? Math.min(maxCap, perRound);
  const rounds = Math.max(1, Math.ceil(chapters / perRound));
  const reviewPerRound = args.batchReview === false ? Math.min(chapters, perRound) : 1;
  const memoryPerRound = args.batchMemory === false ? Math.min(chapters, perRound) : 1;
  const fixMin = 0;
  const fixMax = args.autoFixMode === "none" ? 0 : 2;
  const perRoundMin = 1 + Math.min(chapters, perRound) + reviewPerRound + memoryPerRound + fixMin;
  const perRoundMax = 1 + Math.min(chapters, perRound) + reviewPerRound + memoryPerRound + fixMax;
  return {
    estimatedRequestsMin: target ? rounds * perRoundMin : perRoundMin,
    estimatedRequestsMax: target ? rounds * perRoundMax : perRoundMax,
    legacyRequestsEstimate: Math.max(18, chapters * 4),
    estimatedRounds: rounds,
    maxChaptersPerRun: maxCap,
    lengthMode: args.lengthMode,
    targetChapters: target,
    contextCharsPerChapter: args.coreMemoryFirst === false ? 15000 : 9500,
  };
}

export function useAutoContinue(projectId: string, profiles: ProfileView[]) {
  const [pending, setPending] = useState<{
    args: AutoContinueOptions;
    profile: ProfileView;
    estimate: WorkflowEstimate;
  } | null>(null);
  const [preview, setPreview] = useState<RunPreview | null>(null);
  const [busy, setBusy] = useState(false);

  const start = async (args: AutoContinueOptions, authorized: boolean) => {
    await api(`/api/projects/${projectId}/workflows`, "POST", {
      planId: args.planId,
      profileId: args.profileId,
      kind: "continue",
      authorized,
      lengthMode: args.lengthMode,
      chaptersPerRound: args.chaptersPerRound ?? 4,
      ...(args.lengthMode === "fixed"
        ? {
            targetChapters: args.targetChapters ?? 5,
            outlineMode: "manual",
            outlineCount: args.targetChapters ?? 5,
          }
        : {
            outlineMode: "auto",
            maxChaptersPerRun: args.maxChaptersPerRun ?? 30,
          }),
      autoFixMode: args.autoFixMode ?? "error_only",
      batchReview: args.batchReview ?? true,
      batchMemory: args.batchMemory ?? true,
      coreMemoryFirst: args.coreMemoryFirst ?? true,
      ...(args.stageNote?.trim() ? { stageNote: args.stageNote.trim() } : {}),
    });
    setPending(null);
    setPreview(null);
  };

  const request = async (input: AutoContinueOptions) => {
    const profile = profiles.find((p) => p.id === input.profileId);
    if (!profile) throw new Error("请先在设置中添加模型档案。");
    if (
      input.lengthMode === "fixed" &&
      (input.targetChapters == null ||
        !Number.isInteger(input.targetChapters) ||
        input.targetChapters < 1 ||
        input.targetChapters > 100)
    ) {
      throw new Error("请输入 1–100 之间的整数目标章数。");
    }
    let estimate: WorkflowEstimate;
    try {
      estimate = await api<WorkflowEstimate>(
        `/api/projects/${projectId}/workflows/estimate`,
        "POST",
        {
          planId: input.planId,
          profileId: input.profileId,
          lengthMode: input.lengthMode,
          chaptersPerRound: input.chaptersPerRound ?? 4,
          targetChapters: input.targetChapters ?? null,
          maxChaptersPerRun: input.maxChaptersPerRun ?? 30,
          autoFixMode: input.autoFixMode ?? "error_only",
          batchReview: input.batchReview ?? true,
          batchMemory: input.batchMemory ?? true,
          coreMemoryFirst: input.coreMemoryFirst ?? true,
        },
      );
    } catch (error) {
      if (!profile.isLocal) throw error;
      estimate = buildLocalEstimate(input);
    }

    if (!profile.isLocal) {
      const basePreview = estimate.preview;
      if (!basePreview) throw new Error("无法获取自动续写的云端发送范围，请稍后重试。");
      const perRound = input.chaptersPerRound ?? 4;
      const modeDesc =
        input.lengthMode === "auto_arc"
          ? `自动续写直至全篇通查通过（每轮 ${perRound} 章，末轮可少写，单次上限 ${estimate.maxChaptersPerRun} 章）`
          : `指定续写 ${estimate.targetChapters ?? perRound} 章（每轮 ${perRound} 章，约 ${estimate.estimatedRounds} 轮）`;
      const callDesc = basePreview.note ??
        `本次预计共 ${estimate.estimatedRequestsMin}–${estimate.estimatedRequestsMax} 次请求，异常重试另计。`;
      const fixDesc =
        input.autoFixMode === "none"
          ? "仅标注审查问题，不自动重写"
          : input.autoFixMode === "all"
            ? "自动修订严重与警告级问题"
            : "仅对严重硬伤（error）自动定点修订一次";
      setPreview({
        ...basePreview,
        taskLabel: "分轮滚动自动续写",
        note: `${modeDesc}。${callDesc}单章上下文预算约 ${(estimate.contextCharsPerChapter / 1000).toFixed(1)}k 字。${fixDesc}。${input.batchMemory === false ? "逐章提取记忆" : "每轮批量沉淀卷摘要与核心记忆"}。随时可暂停并断点续跑。`,
      });
    } else {
      setPreview(null);
    }
    setPending({ args: input, profile, estimate });
  };

  const confirmStart = () => {
    if (!pending) return;
    setBusy(true);
    void start(pending.args, !pending.profile.isLocal)
      .catch((e) => {
        notify.error(String(e));
      })
      .finally(() => setBusy(false));
  };

  const dialog = pending ? (
    pending.profile.isLocal ? (
      <Dialog open onOpenChange={(open) => { if (!open && !busy) setPending(null); }}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>确认启动分轮滚动续写</DialogTitle>
            <DialogDescription>
              系统将按每轮 {pending.args.chaptersPerRound ?? 4} 章自动推进（末轮可少写），每轮完成后自动更新记忆与篇章进度，直到全篇通查通过后完结。
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-2 rounded-lg border bg-muted/30 p-3.5 text-xs">
            <div className="flex justify-between gap-2">
              <span className="text-muted-foreground">篇幅控制</span>
              <span className="text-right font-medium">
                {pending.args.lengthMode === "auto_arc"
                  ? `每轮 ${pending.args.chaptersPerRound ?? 4} 章，自动通查完结（安全上限 ${pending.estimate.maxChaptersPerRun} 章）`
                  : `指定续写 ${pending.estimate.targetChapters ?? 4} 章（约 ${pending.estimate.estimatedRounds} 轮）`}
              </span>
            </div>
            <div className="flex justify-between gap-2">
              <span className="text-muted-foreground">预计请求次数</span>
              <span className="text-right font-mono font-semibold text-primary">
                {pending.args.lengthMode === "auto_arc" && !pending.estimate.preview ? "每轮粗估" : "本次预计共"}
                {` ${pending.estimate.estimatedRequestsMin}–${pending.estimate.estimatedRequestsMax} 次（重试另计）`}
              </span>
            </div>
            <div className="flex justify-between gap-2">
              <span className="text-muted-foreground">上下文策略</span>
              <span className="text-right">
                {pending.args.coreMemoryFirst === false
                  ? "标准上下文窗口"
                  : `恒定窗口（~${(pending.estimate.contextCharsPerChapter / 1000).toFixed(1)}k 字/章）`}
              </span>
            </div>
            <div className="flex justify-between gap-2">
              <span className="text-muted-foreground">防脏记忆护栏</span>
              <span className="text-right">
                {pending.args.autoFixMode === "none"
                  ? "只标不自动修"
                  : pending.args.autoFixMode === "all"
                    ? "自动修订全部问题"
                    : "仅自动修严重硬伤（error）"}
              </span>
            </div>
          </div>
          <DialogFooter>
            <Button variant="outline" disabled={busy} onClick={() => setPending(null)}>取消</Button>
            <Button disabled={busy} onClick={confirmStart}>
              {busy ? "启动中…" : "确认并开始续写"}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    ) : (
      <CloudAuthorizeDialog
        open
        preview={preview}
        requestRange={{ min: pending.estimate.estimatedRequestsMin, max: pending.estimate.estimatedRequestsMax }}
        authorizing={busy}
        onOpenChange={(open) => { if (!open && !busy) setPending(null); }}
        onConfirm={confirmStart}
      />
    )
  ) : null;

  return { request, dialog };
}
