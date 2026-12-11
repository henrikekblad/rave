import { create } from "zustand";

/*
 * The questions asked with confirmDialog/choose, waiting for ConfirmDialogHost
 * (ConfirmDialog.tsx) to show them.
 */

/** One button of a question; its value is what the question's promise gives. */
export interface ChoiceButton<T> {
  value: T;
  label: string;
  /** Red: deletes, revokes, signs out… The dialog then starts on Cancel. */
  destructive?: boolean;
}

export interface ChooseOptions<T> {
  title?: string;
  /** The question. Without a title it is the dialog's heading. Line breaks show. */
  message: string;
  /** The buttons after Cancel, the main one last. */
  choices: ChoiceButton<T>[];
  /** Cancel's label (default "Cancel"); Cancel, Escape and a click outside give null. */
  cancelLabel?: string;
}

export interface ConfirmOptions {
  title?: string;
  message: string;
  /** The yes button: name the action ("Delete", "Revoke"), default "OK". */
  confirmLabel?: string;
  cancelLabel?: string;
  /** A red yes button, and the dialog starts on Cancel. */
  destructive?: boolean;
}

export interface Request {
  id: number;
  options: ChooseOptions<unknown>;
  resolve: (value: unknown) => void;
}

interface ConfirmState {
  queue: Request[];
}

let nextId = 1;
export const useConfirmStore = create<ConfirmState>(() => ({ queue: [] }));

export function answer(id: number, value: unknown) {
  const request = useConfirmStore.getState().queue.find((r) => r.id === id);
  if (!request) return;
  useConfirmStore.setState((s) => ({ queue: s.queue.filter((r) => r.id !== id) }));
  request.resolve(value);
}

/**
 * Asks a question with several answers in Rave's own dialog (shown by
 * ConfirmDialogHost) and gives the chosen choice's value, or null when it was
 * cancelled. Questions asked while one is open wait their turn.
 */
export function choose<T>(options: ChooseOptions<T>): Promise<T | null> {
  return new Promise<T | null>((resolve) => {
    const request: Request = {
      id: nextId++,
      options: options as ChooseOptions<unknown>,
      resolve: resolve as (value: unknown) => void,
    };
    useConfirmStore.setState((s) => ({ queue: [...s.queue, request] }));
  });
}

/** Asks a yes/no question in Rave's own dialog instead of the browser's confirm(); true on yes. */
export async function confirmDialog({ confirmLabel, destructive, ...options }: ConfirmOptions): Promise<boolean> {
  const value = await choose({ ...options, choices: [{ value: true, label: confirmLabel ?? "", destructive }] });
  return value === true;
}

/**
 * `const confirm = useConfirm(); if (!(await confirm({ message }))) return;`
 * The function is the same on every render (no dependency to list).
 */
export function useConfirm(): typeof confirmDialog {
  return confirmDialog;
}

/** Cancels every open question (tests, between them; setup.ts imports only this file). */
export function cancelAllConfirms(): void {
  for (const r of useConfirmStore.getState().queue) answer(r.id, null);
}
