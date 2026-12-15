-- Reverse of 0026_project_parent.sql (tests and manual downgrades only).
DROP INDEX project_by_parent;
ALTER TABLE project DROP COLUMN parent_id;
