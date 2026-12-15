-- GitHub sign-in (P2-M12/P2-M09 auth work): a third identity provider. Widened check only.
ALTER TABLE identities DROP CONSTRAINT identities_provider_check;
ALTER TABLE identities ADD CONSTRAINT identities_provider_check
    CHECK (provider IN ('google', 'microsoft', 'github'));
