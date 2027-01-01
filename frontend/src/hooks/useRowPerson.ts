import type { OutgoingKind } from "@/lib/outgoingFolders";
import { useTranslations } from "@/lib/i18n";

interface RowMessage {
  from_name: string;
  from_address: string;
  /** JSON, as the server caches it: `[{"name": "Bob", "address": "bob@example.com"}]`; the column's default is "". */
  to_addresses: string;
}

interface RowPerson {
  /** What the row says: the sender, or "To: Bob +2 more". */
  label: string;
  /** Every recipient, for the tooltip: the label names only the first. */
  title?: string;
  /** Whose circle the row has. */
  name: string;
  address: string;
}

/**
 * The person a list row is about: the sender, and in Sent and Drafts
 * (`outgoing`), where that is always the user, the first recipient. A message
 * sent to Cc or Bcc only has no To and keeps its sender; a draft not
 * addressed yet says so.
 */
export function useRowPerson(message: RowMessage, outgoing: OutgoingKind | undefined): RowPerson {
  const t = useTranslations("mailList");
  const sender = { label: message.from_name || message.from_address, name: message.from_name, address: message.from_address };
  if (!outgoing) return sender;
  const to = JSON.parse(message.to_addresses || "[]") as { name: string | null; address: string }[];
  if (to.length === 0) return outgoing === "drafts" ? { ...sender, label: t("noRecipient") } : sender;
  const names = to.map((a) => a.name || a.address);
  return {
    label: t("toRecipients", { recipient: names[0], extra: to.length - 1 }),
    title: names.join(", "),
    name: to[0].name ?? "",
    address: to[0].address,
  };
}
