export type ToastItem = {
  id: number;
  message: string;
  tone?: "default" | "error";
  undo?: () => void | Promise<void>;
};

export type ConfirmRequest = {
  title: string;
  body: string;
  confirmLabel: string;
  danger?: boolean;
  /** When set, user must type this exact text to enable confirmation. */
  requireTyped?: string;
  onConfirm: () => void | Promise<void>;
};

let seq = 0;

class FeedbackStore {
  toasts = $state<ToastItem[]>([]);
  confirm = $state<ConfirmRequest | null>(null);

  toast(
    message: string,
    opts?: { tone?: "default" | "error"; undo?: () => void | Promise<void> },
  ) {
    const id = ++seq;
    this.toasts = [
      ...this.toasts,
      { id, message, tone: opts?.tone ?? "default", undo: opts?.undo },
    ];
    const ttl = opts?.undo ? 6500 : opts?.tone === "error" ? 5000 : 3200;
    setTimeout(() => this.dismiss(id), ttl);
  }

  dismiss(id: number) {
    this.toasts = this.toasts.filter((t) => t.id !== id);
  }

  ask(req: ConfirmRequest) {
    this.confirm = req;
  }

  closeConfirm() {
    this.confirm = null;
  }
}

export const feedback = new FeedbackStore();
