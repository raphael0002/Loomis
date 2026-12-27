-- Voice channels (phase 5). To the previous server and desktop app each is an ordinary channel.
ALTER TABLE channels
    ADD COLUMN voice boolean NOT NULL DEFAULT false,
    ADD CONSTRAINT channels_voice_check CHECK (NOT (voice AND kind = 'direct'));
