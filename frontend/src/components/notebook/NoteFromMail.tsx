"use client";

import { useState, type ReactNode } from "react";
import { toast } from "sonner";
import { useNotebookEnabled } from "@/hooks/useNotebook";
import { errorMessage } from "@/lib/apiErrors";
import { useTranslations } from "@/lib/i18n";
import { noteFromMail, showNote } from "@/lib/notesCapture";
import { NotePickerDialog } from "./NotePickerDialog";

/** A mail to save: its folder id (as the API gives it) and UID. */
export interface MailForNote {
  folderId: string;
  uid: number;
}

export interface NoteFromMailActions {
  /** Save to note…: the note picker, a new note in the Inbox chosen first, else the end of a note picked. */
  save: (mail: MailForNote) => void;
}

/**
 * "Save to note…" for the open mail (reading pane ⋯ menu, the phone's menu):
 * `actions` is null when the server has no Notes, and `dialog` (the note
 * picker, with "New note in Inbox" chosen first) is to be rendered by the
 * caller. After saving, a toast opens the note.
 */
export function useNoteFromMail(): { actions: NoteFromMailActions | null; dialog: ReactNode } {
  const t = useTranslations("notes.capture");
  const enabled = useNotebookEnabled();
  const [picking, setPicking] = useState<MailForNote | null>(null);

  const run = (mail: MailForNote, noteId?: string) => {
    noteFromMail(mail.folderId, mail.uid, noteId).then(
      (note) => toast.success(noteId ? t("added", { title: note.title }) : t("saved"), { action: { label: t("open"), onClick: () => showNote(note.id) } }),
      (err) => toast.error(errorMessage(err)),
    );
  };

  const dialog = picking ? (
    <NotePickerDialog
      title={t("saveToNoteTitle")}
      confirmLabel={t("save")}
      allowTop={false}
      newNote={{
        label: t("newNoteInInbox"),
        onPick: () => {
          const mail = picking;
          setPicking(null);
          run(mail);
        },
      }}
      onClose={() => setPicking(null)}
      onPick={(id) => {
        const mail = picking;
        setPicking(null);
        if (id) run(mail, id);
      }}
    />
  ) : null;

  return { actions: enabled ? { save: setPicking } : null, dialog };
}
