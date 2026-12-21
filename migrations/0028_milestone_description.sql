-- A milestone's one-line description, shown on its group row in the list (UX-06 D11).
-- Older desktops ignore the new row field.
ALTER TABLE milestones ADD COLUMN description text NOT NULL DEFAULT ''
    CHECK (char_length(description) <= 280);
