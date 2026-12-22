# Security policy

## Supported versions

artic has no stable release yet. Security fixes land on `main` and in the latest published version once releases start.

## Reporting a vulnerability

Report vulnerabilities privately through GitHub: open the repository's **Security** tab and choose **Report a vulnerability**. Use this private channel for a crash in the XAML parser as well. Do not open a public issue or discussion for a security problem.

A useful report includes:

- the affected crate and version (or commit),
- the platform, if the issue is platform-specific,
- steps or a minimal example that reproduce the problem,
- the impact you expect, for example code execution, data exposure or a crash from untrusted XAML.

You can expect a first reply within 7 days. Once a fix is ready, the advisory is published together with the release that contains it, and reporters are credited unless they ask not to be.

## Scope

Loading untrusted XAML with the `xaml-runtime` feature is in scope. By default the loader limits each file to 1 MiB, 4,096 XML elements including the root and property elements, 64 levels of nesting, 256 attributes per element, 32 nested markup extensions, 256 bytes per decoded namespace URI, and 100 diagnostics before a summary. `Loader::read_file` bounds the read. An app that reads the text another way must bound its own read before allocating the source text. `Loader::load` rejects a file that names a code type, and `Loader::load_as` builds only the type the caller requests. In debug builds, view hot reload builds the code type named by each file in the app's views folder, so keep only trusted files there and never use this development feature to load untrusted XAML.

Bugs in third-party dependencies should be reported upstream, but let us know if artic is affected.
