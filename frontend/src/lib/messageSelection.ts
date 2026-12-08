import type { MessageHeader } from "@/types/message";

// IMAP UIDs are only unique within a folder. Tag lists span folders.
export type MessageSelectionKey = number | `${number}:${string}`;

export function messageSelectionKey(message: Pick<MessageHeader, "uid" | "folder_name">, acrossFolders: boolean): MessageSelectionKey {
  return acrossFolders ? `${message.uid}:${message.folder_name}` : message.uid;
}

export function selectedMessageRef(key: MessageSelectionKey, activeFolder: string): { uid: number; folder: string } {
  if (typeof key === "number") return { uid: key, folder: activeFolder };
  const separator = key.indexOf(":");
  return { uid: Number(key.slice(0, separator)), folder: key.slice(separator + 1) };
}
