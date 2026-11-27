#!/usr/bin/env python3
"""Print a machine-readable debian/copyright file (DEP-5) for app_killer."""
import os, sys

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
repo = sys.argv[1] if len(sys.argv) > 1 else ""
mit = open(os.path.join(root, "LICENSE-MIT")).read().split("\n\n", 2)[2]  # drop title + copyright line

def indent(t):
    return "\n".join(" " + l if l.strip() else " ." for l in t.strip().splitlines())

print("Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/")
print("Upstream-Name: app_killer")
if repo:
    print(f"Source: {repo}")
print("""Comment: The binary is statically linked with Rust crates, the Rust standard
 library and musl libc. Their licenses and notices are reproduced in
 /usr/share/doc/app-killer/THIRD-PARTY-LICENSES.md.gz and
 /usr/share/doc/app-killer/RUST-STD-LICENSES.html.gz.

Files: *
Copyright: 2026 kaiju_killer
License: MIT or Apache-2.0

License: MIT""")
print(indent(mit))
print("""
License: Apache-2.0
 Licensed under the Apache License, Version 2.0 (the "License");
 you may not use this file except in compliance with the License.
 You may obtain a copy of the License at
 .
 http://www.apache.org/licenses/LICENSE-2.0
 .
 Unless required by applicable law or agreed to in writing, software
 distributed under the License is distributed on an "AS IS" BASIS,
 WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 See the License for the specific language governing permissions and
 limitations under the License.
 .
 On Debian systems, the complete text of the Apache License, Version 2.0
 can be found in "/usr/share/common-licenses/Apache-2.0".""")
