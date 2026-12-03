export type LintInput = {
  filename: string;
  text: string;
};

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

export type LintRequest = { id: number; input: LintInput };
export type LintReply = { id: number; report?: LintReport };
