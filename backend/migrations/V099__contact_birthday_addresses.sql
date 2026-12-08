-- A contact's birthday (YYYY-MM-DD, --MM-DD without the year, or '') and
-- postal addresses (JSON: [{"street","city","region","postal_code",
-- "country","types","label"}]).
ALTER TABLE contacts ADD COLUMN birthday TEXT NOT NULL DEFAULT '';
ALTER TABLE contacts ADD COLUMN addresses TEXT NOT NULL DEFAULT '[]';
