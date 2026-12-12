-- Follow-up to 20261212090000_request_actor_and_fixes.sql.
--
-- A BEFORE DELETE trigger must return OLD to let the delete proceed. The
-- previous version returned NULL, which cancelled every project_members
-- deletion, so the ON DELETE CASCADE from `projects` left orphaned member
-- rows behind. Returning OLD both allows the project cascade and makes
-- explicit project-member removal work as intended.

CREATE OR REPLACE FUNCTION remove_member_from_project() RETURNS trigger AS $$
DECLARE
    active_tasks int;
BEGIN
    -- The parent project is already gone when this row is removed by the
    -- ON DELETE CASCADE; the manager guard must not block that path.
    IF NOT EXISTS (SELECT 1 FROM projects WHERE id = OLD.project_id) THEN
        RETURN OLD;
    END IF;

    -- validates that the user is not manager and has no opened tasks
    IF OLD.project_role = 'manager' THEN
        RAISE EXCEPTION 'Can not delete manager';
    END IF;

    SELECT COUNT(*) INTO active_tasks FROM tasks
    WHERE assignee_id = OLD.user_id;

    IF active_tasks > 0 THEN
        RAISE EXCEPTION 'User have active tasks: %', active_tasks;
    END IF;

    RETURN OLD;
END;
$$ LANGUAGE plpgsql;
