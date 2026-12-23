### Changed
- The six digits of an authenticator app are typed into a field drawn as `000-000`, at sign-in, when confirming an older
  session and in the set-up (`CodeField` of kern 0.19.0). It takes a pasted code with a space or a hyphen and drops
  everything that is not a digit (#382).
- The widths of forms, content and the page come from kern's tokens; the app has no width token of its own any more (#382).
