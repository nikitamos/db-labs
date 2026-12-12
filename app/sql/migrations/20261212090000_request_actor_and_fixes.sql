-- Request-scoped authorization and follow-up fixes.
--
-- Every HTTP request now runs inside a transaction that creates the temporary
-- table `request_actor`. It holds exactly one row: the authenticated user id.
-- The application layer still passes `actor_id` to the DB functions, but the
-- authoritative identity for permission checks is the transaction-local row.

-- ---------------------------------------------------------------------------
-- Authorization helper
-- ---------------------------------------------------------------------------

CREATE OR REPLACE FUNCTION authorize_for(
    actor_id integer,
    requested_permission varchar
)
RETURNS void
LANGUAGE plpgsql
AS $$
DECLARE
    request_user_id integer;
BEGIN
    -- `request_actor` is a TEMP table created by the application's unit of
    -- work. It may be absent when a function is invoked outside a request
    -- (migrations, maintenance scripts), in which case we fall back to the
    -- explicit argument.
    IF to_regclass('pg_temp.request_actor') IS NOT NULL THEN
        EXECUTE 'SELECT user_id FROM request_actor LIMIT 1'
            INTO request_user_id;
    END IF;

    IF request_user_id IS NULL THEN
        request_user_id := actor_id;
    END IF;

    IF NOT check_permission(request_user_id, requested_permission) THEN
        RAISE EXCEPTION
            'permission denied: user % lacks permission %',
            request_user_id,
            requested_permission
            USING ERRCODE = '42501';
    END IF;
END;
$$;


-- ---------------------------------------------------------------------------
-- Status reads
-- ---------------------------------------------------------------------------
-- `statuses.color` is the `Color` domain (a domain over integer). Returning it
-- directly from a function declared to return `integer` makes PL/pgSQL raise
-- "structure of query does not match function result type", so cast it back to
-- the base type explicitly.

CREATE OR REPLACE FUNCTION read_status(
    actor_id integer,
    p_status_id integer
)
RETURNS TABLE (
    id integer,
    name varchar,
    color integer,
    ready boolean,
    pending boolean
)
LANGUAGE plpgsql
AS $$
BEGIN
    PERFORM authorize_for(actor_id, 'read_statuses');

    RETURN QUERY
    SELECT
        s.id,
        s.name,
        s.color::integer,
        s.ready,
        s.pending
    FROM statuses AS s
    WHERE s.id = p_status_id;
END;
$$;

CREATE OR REPLACE FUNCTION read_statuses(actor_id integer)
RETURNS TABLE (
    id integer,
    name varchar,
    color integer,
    ready boolean,
    pending boolean
)
LANGUAGE plpgsql
AS $$
BEGIN
    PERFORM authorize_for(actor_id, 'read_statuses');

    RETURN QUERY
    SELECT
        s.id,
        s.name,
        s.color::integer,
        s.ready,
        s.pending
    FROM statuses AS s
    ORDER BY s.id;
END;
$$;


-- ---------------------------------------------------------------------------
-- Project member removal
-- ---------------------------------------------------------------------------
-- When a project is deleted, `project_members` rows are removed by the
-- `ON DELETE CASCADE` foreign key. At that point the parent project row is
-- already gone, and the manager guard must not block the cascade. Only apply
-- the guard when the project still exists (an explicit member removal).

CREATE OR REPLACE FUNCTION remove_member_from_project() RETURNS trigger AS $$
DECLARE
    active_tasks int;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM projects WHERE id = OLD.project_id) THEN
        RETURN NULL;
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

    RETURN NULL;
END;
$$ LANGUAGE plpgsql;
