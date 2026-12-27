#!/usr/bin/env bun
// A manual dispatch may target an existing tag. It must never publish.
const workflow = Bun.YAML.parse(
  await Bun.file(".github/workflows/release.yml").text(),
);
for (const [name, job] of Object.entries(workflow.jobs)) {
  if (
    job.permissions?.contents === "write" &&
    job.if !== "github.event_name == 'push' && github.ref_type == 'tag'"
  ) {
    throw Error(`Manual dispatch could run write-enabled job ${name}`);
  }
}
