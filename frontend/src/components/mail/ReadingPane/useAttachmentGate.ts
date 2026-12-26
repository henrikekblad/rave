import { useCallback, useRef, useState } from "react";
import { confirmRiskyAttachment, needsConfirm } from "@/lib/attachmentRisk";
import { useTranslations } from "@/lib/i18n";
import type { AttachmentMeta } from "@/types/generated/AttachmentMeta";

type Gated = Pick<AttachmentMeta, "id" | "risk" | "filename">;

/**
 * The question before a risky attachment of the message `messageKey` is
 * opened, downloaded or saved to Files (lib/attachmentRisk), asked once per
 * attachment: after a yes the others go ahead. `ask(att)` is true at once
 * when nothing needs asking (or it was answered), else the answer to come.
 */
export function useAttachmentGate(messageKey: string): {
  allowed: (att: Gated) => boolean;
  ask: (att: Gated) => true | Promise<boolean>;
  /** `then` once the attachment may go ahead (at once, or after a yes). */
  run: (att: Gated, then: () => void) => void;
} {
  const t = useTranslations("reader.attachmentRisk");
  const tr = useTranslations("reader");
  // Read at once by a download clicked again after the yes (a ref), and
  // drawn (the state: a chip may be dragged out then).
  const yes = useRef(new Set<string>());
  const [, setAnswered] = useState(0);
  const keyOf = useCallback((att: Gated) => `${messageKey}\n${att.id}`, [messageKey]);
  const allowed = useCallback((att: Gated) => !needsConfirm(att) || yes.current.has(keyOf(att)), [keyOf]);
  const ask = useCallback(
    (att: Gated): true | Promise<boolean> => {
      if (allowed(att)) return true;
      return confirmRiskyAttachment(t, att, tr("attachments.attachment")).then((ok) => {
        if (ok) {
          yes.current.add(keyOf(att));
          setAnswered((n) => n + 1);
        }
        return ok;
      });
    },
    [allowed, keyOf, t, tr],
  );
  const run = useCallback(
    (att: Gated, then: () => void) => {
      const go = ask(att);
      if (go === true) then();
      else void go.then((ok) => ok && then());
    },
    [ask],
  );
  return { allowed, ask, run };
}
