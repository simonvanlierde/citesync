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

export type LintBatchReport =
  | { jsonl: string }
  | {
      schema_version: number;
      tool: { name: string; version: string };
      summary: { files: number; errors: number; warnings: number; info: number };
      findings: LintReport["findings"];
      errors: unknown[];
    };

export type LintOperation =
  | { kind: "single"; input: LintInput }
  | { kind: "batch"; input: LintBatchInput }
  | { kind: "export"; input: ExportInput };
export type LintRequest = { id: number } & LintOperation;
export type LintReply = { id: number } & (
  | { kind: "single"; report?: LintReport }
  | { kind: "batch"; report?: LintBatchReport }
  | { kind: "export"; report?: ExportReport }
);
