# Security policy

ECHeeweb is in early development, and it is not ready for use. No release
is supported yet.

## Report a vulnerability

Report a security problem privately. Do not open a public issue for it.

1. Open the [private advisory form](https://github.com/OpenHATOS/ECHeeweb/security/advisories/new).
2. Describe the problem, the affected code, and the steps to reproduce it.
3. The maintainers reply through the advisory. They decide the fix and the
   disclosure date with you.

## Areas of special care

The code in these areas needs extra review. Say in the report if your finding
touches one of them:

- Sandboxing and process isolation of web content.
- TLS and certificate validation.
- The automation endpoints (API server, MCP server, automation protocol).
- Storage of cookies, saved credentials and other secrets.
- The update path, when it exists.
