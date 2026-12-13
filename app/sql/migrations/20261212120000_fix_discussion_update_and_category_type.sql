-- Fix discussion post updates. `validate_no_message_cycles` referenced a
-- column named `parent`, but `discussion_posts` stores the parent link in
-- `parent_id`, so every UPDATE failed with
-- `record "new" has no field "parent"`.
CREATE OR REPLACE FUNCTION validate_no_message_cycles() RETURNS trigger AS $$
DECLARE
parent_created_at TIMESTAMP;
BEGIN
    -- validates that each of the message's parents does not refer to the message

    IF NEW.created_at <> OLD.created_at THEN
        RAISE EXCEPTION 'It is forbidden to update creation time of the post';
    END IF;

    IF NEW.parent_id <> OLD.parent_id THEN
        RAISE EXCEPTION 'It is forbidden to reparent posts';
    END IF;

    SELECT created_at FROM discussion_posts
    INTO parent_created_at
    WHERE id = NEW.parent_id;

    IF NEW.created_at > parent_created_at THEN
        RAISE EXCEPTION 'Child can not be created before parent: potential post cycle detected';
    END IF;

    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

-- Fix category updates. `modify_category` declared its badge colour as
-- `integer` while `categories.badge_color` uses the `Color` domain, so
-- PostgreSQL rejected the RETURN QUERY with
-- `structure of query does not match function result type`.
-- The return type changes, so the old signature has to be dropped first.
DROP FUNCTION IF EXISTS modify_category(integer, varchar, integer, integer, integer);

CREATE OR REPLACE FUNCTION modify_category(
    actor_id integer,
    p_name varchar,
    p_badge_color Color,
    p_urgency integer,
    p_category_id integer
)
RETURNS TABLE (
    id integer,
    name varchar(24),
    badge_color Color,
    urgency integer
)
LANGUAGE plpgsql
AS $$
BEGIN
    PERFORM authorize_for(actor_id, 'modify_categories');

    RETURN QUERY
    WITH updated AS (
        UPDATE categories AS c
        SET name = COALESCE(p_name, c.name),
            badge_color = COALESCE(p_badge_color, c.badge_color),
            urgency = COALESCE(p_urgency, c.urgency)
        WHERE c.id = p_category_id
        RETURNING
            c.id,
            c.name,
            c.badge_color,
            c.urgency
    )
    SELECT
        updated.id,
        updated.name,
        updated.badge_color,
        updated.urgency
    FROM updated;
END;
$$;
