import type { MemoryCategory, MemoryStatus } from "@/lib/domain";

export type PastedMemoryCard = {
  category: MemoryCategory;
  title: string;
  key: string;
  content: string;
  status: MemoryStatus;
};

function detectCategory(heading: string): MemoryCategory {
  const h = heading.trim();
  if (/人物|角色|主角|配角/.test(h)) return "character";
  if (/时间线|大事记|事件|历程|节点/.test(h)) return "timeline";
  if (/悬念|伏笔|谜团|线索|未解/.test(h)) return "thread";
  if (/文风|风格|叙事|笔法|语调/.test(h)) return "style";
  return "story-bible";
}

function defaultStatusFor(category: MemoryCategory): MemoryStatus {
  if (category === "thread") return "open";
  if (category === "style") return "confirmed";
  return "confirmed";
}

function normalizeKey(category: MemoryCategory, title: string, fallbackIndex: number): string {
  const clean = title
    .trim()
    .replace(/[#*_`\[\]()（）:：]/g, "")
    .replace(/\s+/g, "-")
    .slice(0, 48);
  return clean ? `${category}:${clean}` : `${category}:imported-${fallbackIndex}`;
}

/**
 * 将用户粘贴的 Markdown/TXT 设定文档按二级/三级标题自动拆分为 5 大核心记忆卡片。
 * 若文档不含标题，则整体保存为一张「世界与规则」主设定卡，无需消耗任何模型 Token。
 */
export function parsePastedSettingDoc(raw: string): PastedMemoryCard[] {
  const text = raw.replace(/\r\n/g, "\n").trim();
  if (!text) return [];

  const lines = text.split("\n");
  const sections: { heading: string; body: string[] }[] = [];
  let current: { heading: string; body: string[] } | null = null;

  for (const line of lines) {
    const match = line.match(/^#{1,3}\s+(.+)$/);
    if (match) {
      if (current && current.body.join("\n").trim()) {
        sections.push(current);
      }
      current = { heading: match[1].trim(), body: [] };
    } else {
      if (!current) {
        current = { heading: "核心设定总览", body: [] };
      }
      current.body.push(line);
    }
  }
  if (current && current.body.join("\n").trim()) {
    sections.push(current);
  }

  const cards: PastedMemoryCard[] = [];
  let seq = 1;

  for (const section of sections) {
    const category = detectCategory(section.heading);
    const bodyText = section.body.join("\n").trim();
    if (!bodyText) continue;

    // 对于「人物档案」或「未解悬念」，若包含 `- 名称：描述` 列表项则拆成独立卡片
    if (category === "character" || category === "thread") {
      const bullets = bodyText
        .split("\n")
        .map((l) => l.trim())
        .filter((l) => /^[-*•]\s+/.test(l));
      const nonEmptyLines = bodyText
        .split("\n")
        .map((l) => l.trim())
        .filter(Boolean);

      if (bullets.length > 0 && bullets.length === nonEmptyLines.length) {
        for (const bullet of bullets) {
          const stripped = bullet.replace(/^[-*•]\s+/, "").trim();
          const sep = stripped.match(/^([^：:]{1,40})[：:]\s*(.+)$/);
          const title = sep ? sep[1].trim() : stripped.slice(0, 24);
          const content = sep ? sep[2].trim() : stripped;
          cards.push({
            category,
            title,
            key: normalizeKey(category, title, seq++),
            content,
            status: defaultStatusFor(category),
          });
        }
        continue;
      }
    }

    cards.push({
      category,
      title: section.heading,
      key: normalizeKey(category, section.heading, seq++),
      content: bodyText,
      status: defaultStatusFor(category),
    });
  }

  return cards;
}
