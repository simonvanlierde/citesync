export type LintInput = {
  filename: string;
  text: string;
};

export type LintBatchInput = {
  files: Record<string, string>;
  format: string;
};

export type ExportInput = {
  files: Record<string, string>;
  format?: string;
  source?: string;
  tags: string[];
  dataset_codemeta?: string;
  dataset_license?: string;
};

export type ExportReport = { format: string; text: string; notes: string[] };

export type RepositoryInput = ExportInput & { report_format?: string };
export type PlanInput = { operation: "check" | "write" | "init"; payload: RepositoryInput };

type RuleSummary = { rule: string; severity: string; summary: string; url: string };
type ReportEnvelope = {
  schema_version: number;
  tool: { name: string; version: string };
  errors: unknown[];
};
type RulesReport = ReportEnvelope &
  ({ rules: RuleSummary[] } | { rule: RuleSummary & { details: string; help: string } });

export type RulesResult = { report: RulesReport; error?: never } | { error: string; report?: never };

export type LintReport = {
  file: string;
  findings: {
    rule: string;
    severity: string;
    file: string;
    term: string | null;
    message: string;
    help: string;
    url: string;
    line: number | null;
    column: number | null;
  }[];
};

type FindingsReport<File extends string | null = string> = ReportEnvelope & {
  summary: { files: number; errors: number; warnings: number; info: number };
  findings: (Omit<LintReport["findings"][number], "file"> & { file: File })[];
};
export type LintBatchReport = { jsonl: string } | FindingsReport;
type EditedFiles = { files: Record<string, string>; diff: string };
export type PlanReport =
  | FindingsReport<string | null>
  | (FindingsReport<string | null> & EditedFiles & { fixed: number })
  | (ReportEnvelope & EditedFiles & { written: string; notes: string[] });

export type GenerationInput = LintInput & { archive: boolean };
export type GenerationReport = {
  files: Record<string, string>;
  templates: Record<string, string>;
  findings: FindingsReport<string | null>["findings"];
  review: { original: string; given: string; family: string }[];
  notes: string[];
  template_notes: string[];
  zip?: string;
};

export type LintOperation =
  | { kind: "single"; input: LintInput }
  | { kind: "batch"; input: LintBatchInput }
  | { kind: "plan"; input: PlanInput }
  | { kind: "rules"; input: { rule?: string } }
  | { kind: "export"; input: ExportInput }
  | { kind: "generate"; input: GenerationInput };
export type LintRequest = { id: number } & LintOperation;
export type LintReply = { id: number } & (
  | { kind: "single"; report?: LintReport }
  | { kind: "batch"; report?: LintBatchReport }
  | { kind: "plan"; report?: PlanReport }
  | { kind: "rules"; result?: RulesResult }
  | { kind: "export"; report?: ExportReport }
  | { kind: "generate"; report?: GenerationReport }
);
