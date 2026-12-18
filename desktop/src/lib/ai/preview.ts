export type RunPreview = {
  taskType: string;
  taskLabel: string;
  provider: string;
  providerLabel: string;
  model: string;
  isLocal: boolean;
  unitCount: number;
  chapterCount?: number;
  skippedCount?: number;
  matchedChapters?: string[];
  unitLabel: string;
  totalChars: number;
  requestCount?: number;
  avgPromptChars?: number;
  estimatedPromptChars: number;
  sampleText: string;
  note: string;
};
