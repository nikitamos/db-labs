## Common
* [ ] Log actor id

## Auth
* [ ] Logout
* [ ] Email for password recovery

## Granular Permissions
### Projects Manager
* [ ] Assign personnel to tasks of managed projects
* [ ] Create/modify/remove tasks and categories
### Project Employee
* [ ] Modify status of assigned tasks > separate endpoint
* [ ] View tasks of assigned projects, participate in discussion
### Project Observer
* [ ] View project status, participate in discussion

## Misc
* [ ] Allow assign only project members whe creating a task in the project

## Requirements
* [ ] Unify Manager and Project Director

## Misc
* [ ] 'Data consistency error: permission denied' returns code 400, should return 403.

## UI
* [ ] Remove manager column from Project list
* [ ] Add Search (use existing queries)
* [ ] Project detail view is missing navigational properties in the task section. Use existing view `project_with_nav`. You may modify the entity
  (e.g. replace `Relation<Page<X>>` with just `Vec<X>`) and the service (make `fetch_full` function select from `project_with_nav`).
* [ ] Inconsistent style in list views: projects and users use button view to navigate, tasks use the task name as a link.
  Make projects and users also use the links.
* [ ] `/tasks/new` form can't input the project: it always results in error. probably it should be removed completely
* [ ] Discussions should be displayed on tasks pages in a tree. All modification operations should also be performed there. Remove
  the Discussions global menu and add a new card for discussions to the task view.
* [ ] Project creation form should contain dropdown list for managers instead of Manger user ID input.
* [ ] Task page should have reference to the project.
* [ ] Reports should be moved to the project page (for per-project reports) and to user page (for per-user reports).
* [ ] `task_status_table.sql` query should be used to display kanban-like board on the dashboard page.

## Broken permissions
* [ ] Managers can modify project managed by another manager. This should be prohibited on the database and UI level.
