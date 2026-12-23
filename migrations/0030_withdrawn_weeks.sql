-- A sent week can be taken back (P2-M14 F): one more status, which nobody decided. The previous
-- server never writes it, and the previous desktop build is told `rejected` instead.
ALTER TABLE week_approvals DROP CONSTRAINT week_approvals_status_check;
ALTER TABLE week_approvals ADD CONSTRAINT week_approvals_status_check
    CHECK (status IN ('submitted', 'approved', 'rejected', 'withdrawn'));
ALTER TABLE week_approvals DROP CONSTRAINT week_approvals_check;
ALTER TABLE week_approvals ADD CONSTRAINT week_approvals_check
    CHECK ((status IN ('submitted', 'withdrawn')) = (decided_by IS NULL));
