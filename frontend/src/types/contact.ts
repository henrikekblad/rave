/** A contact stored in the user's address book. */
export type Contact = {
  id: string;
  email: string;
  name: string;
  company: string;
  notes: string;
  is_favorite: boolean;
  last_contacted: string | null;
  contact_count: number;
  /** How the contact was created: "manual", "import", "email", or "carddav" (from an address book). */
  source: string;
  created_at: string;
  updated_at: string;
  /** The address book (of a calendar & contacts account) it is kept in; null: in Rave only. */
  book_id?: number | null;
  phones?: string[];
  /** Addresses after `email`. */
  emails?: string[];
};

/** An address book contacts come from (GET /api/contacts/books). */
export type ContactBook = {
  id: number;
  name: string;
  /** The account's name. */
  account: string;
  /** The server lets you change it: new contacts can be created in it. */
  can_write: boolean;
};

/** What the contact form saves. */
export type ContactInput = {
  name: string;
  email: string;
  company?: string;
  notes?: string;
  phones?: string[];
  emails?: string[];
  /** A new contact: the address book to create it in. */
  book_id?: number | null;
};

/** Response from GET /api/contacts. */
export type ContactsResponse = {
  contacts: Contact[];
  total_count: number;
};

/** A contact group (mailing list / label). */
export type ContactGroup = {
  id: string;
  name: string;
  member_count: number;
  created_at: string;
  updated_at: string;
};
