import { useRef, useState } from "react";
import { Link, useNavigate, useRevalidator } from "react-router-dom";
import { Copy, GitBranch } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { Label } from "@/components/ui/label";
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogFooter, DialogDescription } from "@/components/ui/dialog";
import type { ChapterSummary } from "@/lib/chapters-view";
import type { ContinuationPlanView } from "@/lib/continuation-view";
import { resolveChapterInput } from "@/lib/continuation-view";

export type ForkOrigin = {
  sourceProjectId: string;
  sourceProjectName: string;
  chapterTitle: string;
  volumeTitle?: string | null;
  ordinal: number;
  sourceExists: boolean;
};

export function forkMatch(chapters: ChapterSummary[], input: string) {
  const digits = input.trim().replace(/[０-９]/g, c => String(c.charCodeAt(0) - 0xff10));
  if (chapters.length < 2) return "至少需要两章才能创建分支项目。";
  if (!digits) return "请输入全书章号。";
  if (!/^\d+$/.test(digits)) return "章号只能填写正整数。";
  const { chapter, ordinal } = resolveChapterInput(chapters, digits);
  if (ordinal === chapters.length) return "已是末章，请使用结局续写。";
  if (!chapter || !ordinal) return `请输入 1–${chapters.length - 1} 之间的章号。`;
  return { chapter, ordinal };
}

export function ProjectFork({ projectId, chapters, origin, disabled }: {
  projectId: string; chapters: ChapterSummary[]; origin?: ForkOrigin; disabled: boolean;
}) {
  const [open, setOpen] = useState(false);
  if (origin) return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm text-muted-foreground">
      <span className="font-medium text-foreground">分支项目</span>
      <span>来自《{origin.sourceProjectName}》第 {origin.ordinal} 章 · {[origin.volumeTitle, origin.chapterTitle].filter(Boolean).join(" · ")}</span>
      {origin.sourceExists && <Link className="text-primary underline" to={`/projects/${origin.sourceProjectId}/continuation`}>查看原项目</Link>}
      <span className="w-full">继承第 1–{origin.ordinal} 章，首次从第 {origin.ordinal + 1} 章开始续写。</span>
    </div>
  );
  return <>
    <Button variant="outline" disabled={disabled} onClick={() => setOpen(true)}><GitBranch />创建分支项目</Button>
    {open && <ForkDialog projectId={projectId} source={{ chapters }} close={() => setOpen(false)} />}
  </>;
}

export function HistoryFork({ projectId, plan }: {
  projectId: string; plan: ContinuationPlanView;
}) {
  const [open, setOpen] = useState(false);
  return <>
    <Button variant="outline" size="sm" onClick={() => setOpen(true)}><Copy />复制为独立项目</Button>
    {open && <ForkDialog projectId={projectId} source={{ plan }} close={() => setOpen(false)} />}
  </>;
}

function ForkDialog({ projectId, source, close }: {
  projectId: string;
  source: { chapters: ChapterSummary[] } | { plan: ContinuationPlanView };
  close: () => void;
}) {
  const navigate = useNavigate();
  const refresh = useRevalidator();
  const [input, setInput] = useState("");
  const [name, setName] = useState("");
  const [requirement, setRequirement] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const pending = useRef<{ payload: string; requestId: string } | null>(null);
  const history = "plan" in source ? source.plan : null;
  const match = "chapters" in source ? forkMatch(source.chapters, input) : null;
  async function create() {
    if (typeof match === "string" || !name.trim() || busy) return;
    const values = match
      ? { startChapterId: match.chapter.id, expectedOrdinal: match.ordinal, name: name.trim(), requirement: requirement.trim() }
      : { name: name.trim() };
    const payload = JSON.stringify(values);
    if (pending.current?.payload !== payload) pending.current = { payload, requestId: crypto.randomUUID() };
    setBusy(true);
    setError("");
    try {
      const endpoint = history ? `/api/projects/${projectId}/plans/${history.id}/fork` : `/api/projects/${projectId}/fork`;
      const response = await fetch(endpoint, {
        method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ...values, requestId: pending.current.requestId }),
      });
      const result = await response.json();
      if (!response.ok || !result.project?.id) throw new Error(result.error || "创建失败，请重试。");
      await navigate(`/projects/${result.project.id}/continuation`);
    } catch (e) {
      setError(e instanceof Error ? e.message : "创建失败，请重试。");
      await refresh.revalidate();
      setBusy(false);
    }
  }
  return <Dialog open onOpenChange={next => { if (!next && !busy) close(); }}>
    <DialogContent className="max-h-[90vh] overflow-y-auto">
      <DialogHeader>
        <DialogTitle>{history ? "复制为独立项目" : "创建分支项目"}</DialogTitle>
        <DialogDescription>{history
          ? "新项目会沿用这个方向的章纲、草稿和创作记忆。已有草稿可能包含当时参考的原著后续情节。"
          : "复制分叉章及之前的正文和可核实的前情记忆。原项目保持不变。"}</DialogDescription>
      </DialogHeader>
      {history && <p className="rounded-lg bg-muted p-3 text-sm font-medium">{history.direction}</p>}
      {match !== null && <>
        <Label htmlFor="fork-ordinal">全书章号</Label>
        <Input id="fork-ordinal" inputMode="numeric" value={input} disabled={busy} onChange={e => setInput(e.target.value)} />
        <div aria-live="polite" className="rounded-lg bg-muted p-3 text-sm">
          {typeof match === "string" ? match : <>
            <p className="font-medium">{[match.chapter.volumeTitle, match.chapter.rawTitle].filter(Boolean).join(" · ")}</p>
            <p>继承第 1–{match.ordinal} 章，从第 {match.ordinal + 1} 章开始</p>
          </>}
        </div>
      </>}
      <Label htmlFor="fork-name">新项目名称</Label>
      <Input id="fork-name" maxLength={120} value={name} disabled={busy} onChange={e => setName(e.target.value)} />
      {!history && <>
        <Label htmlFor="fork-requirement">创作要求（可选）</Label>
        <Textarea id="fork-requirement" value={requirement} disabled={busy} onChange={e => setRequirement(e.target.value)} />
        <p className="text-xs text-muted-foreground">将带入新项目的续写规划，可稍后编辑</p>
      </>}
      {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
      <DialogFooter>
        <Button variant="outline" disabled={busy} onClick={close}>取消</Button>
        <Button disabled={busy || typeof match === "string" || !name.trim()} onClick={() => void create()}>
          {busy ? "正在创建…" : history ? "复制并进入项目" : "创建并进入项目"}
        </Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>;
}
