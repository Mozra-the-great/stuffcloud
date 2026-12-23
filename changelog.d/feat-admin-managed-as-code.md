### Added
- Settings groups can be marked as managed as code: `PUT /api/v1/settings/<group>?managed=true|false`, or
  `stuffcloud-app settings put <group> --managed <true|false>`. `meta.managed` shows the mark, every other write keeps
  it, and nothing is refused because of it (ADR 0010 addendum). (#39)
- The answer to a change of a role or state, a dry run too, names the API tokens that it revokes in `affected_tokens`,
  for persons and for service accounts. (#39)
- The list of invitations says who made each one (`created_by`, `actor`). (#39)
- Invitations on the host: `stuffcloud-app invitation list|create|revoke`. (#39)
