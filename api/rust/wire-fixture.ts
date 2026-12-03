import { engine, options } from "./engine";
import type { FetchOne } from "./transport";
import { createWorker } from "./worker";

let canceled = 0;
let fetched = 0;
const record = '{"@context":"https://w3id.org/codemeta/3.0","name":"River notebook","madeUpProperty":"example"}';
const cff = "# keep this comment\r\ncff-version: 1.2.0\r\ntitle: River notebook\r\n";
const reference = {
  message: {
    DOI: "10.1234/river",
    title: ["River notebook"],
    author: [{ given: "Ada", family: "Example" }],
    issued: { "date-parts": [[2021, 3, 7]] },
    "container-title": ["Water Notebook Journal"],
    type: "journal-article",
    page: "S12–S19",
  },
};
const dataset = {
  data: {
    attributes: {
      doi: "10.1234/estuary",
      titles: [{ title: "Estuary data" }],
      creators: [{ name: "Example, Ada", nameType: "Personal" }],
      types: { resourceTypeGeneral: "Dataset" },
      publicationYear: 2020,
    },
  },
};

const atom = `<feed xmlns="http://www.w3.org/2005/Atom" xmlns:arxiv="http://arxiv.org/schemas/atom">
  <entry>
    <id>https://arxiv.org/abs/2612.01234v3</id>
    <published>2026-12-01T10:00:00Z</published>
    <title>River field notes</title>
    <author><name>Ada Example</name></author>
    <link rel="alternate" href="https://arxiv.org/abs/2612.01234v3"/>
    <arxiv:primary_category term="cs.DL"/>
  </entry>
</feed>`;
const revision = "a".repeat(40);
const repoCitation = `cff-version: 1.2.0
title: River notebook
authors: [{given-names: Ada, family-names: Example}]
preferred-citation:
  type: article
  title: The river notebook field study
  authors: [{given-names: Ada, family-names: Example}]
  journal: Water Notebook Journal
`;

const upstream: FetchOne = async (target, init) => {
  const url = new URL(target);
  if (init.redirect !== "manual" || !init.signal) throw new Error("expected bounded manual fetch");
  if (url.hostname === "api.crossref.org") {
    switch (decodeURIComponent(url.pathname)) {
      case "/works/10.1234/estuary":
        return new Response(null, { status: 404 });
      case "/works/10.1234/moved":
        return new Response(null, { status: 308, headers: { location: "https://example.test/unexpected" } });
      case "/works/10.1234/river":
        return Response.json(reference);
      case "/works/10.1234/overflow":
        return new Response(" ".repeat(4_000_001));
      case "/works/10.1234/slow":
        await delay(init.signal);
        break;
    }
  }
  if (url.hostname === "api.datacite.org" && decodeURIComponent(url.pathname) === "/dois/10.1234/estuary")
    return Response.json(dataset);
  if (url.hostname === "export.arxiv.org" && url.pathname === "/api/query") {
    return new Response(atom, { headers: { "content-type": "application/atom+xml" } });
  }
  if (
    url.hostname === "api.github.com" &&
    url.pathname.startsWith("/repos/river-lab/") &&
    url.pathname.endsWith("/commits")
  ) {
    return Response.json([{ sha: revision }]);
  }
  if (url.hostname === "raw.githubusercontent.com") {
    if (url.pathname === `/river-lab/notebook/${revision}/CITATION.cff`) return new Response(repoCitation);
    if (url.pathname === `/river-lab/data/${revision}/CITATION.cff`) return new Response(null, { status: 404 });
    if (url.pathname === `/river-lab/data/${revision}/codemeta.json`)
      return Response.json({
        "@context": "https://w3id.org/codemeta/3.0",
        "@type": "Dataset",
        name: "River data",
        author: [{ "@type": "Person", givenName: "Ada", familyName: "Example" }],
      });
  }
  if (url.hostname === "example.test") {
    const headers = { "content-type": "application/json" };
    switch (url.pathname) {
      case "/codemeta.json":
        fetched += 1;
        return new Response(record, { headers });
      case "/CITATION%2Ecff":
        return new Response(cff, { headers: { "content-type": "application/octet-stream" } });
      case "/bad.json":
        return new Response(new Uint8Array([0x61, 0xff]), { headers });
      case "/redirect":
        return new Response(null, { status: 302, headers: { location: "/codemeta.json" } });
      case "/loop":
        return new Response(null, { status: 301, headers: { location: "/loop" } });
      case "/overflow":
        return new Response(
          new ReadableStream({
            start(controller) {
              controller.enqueue(new Uint8Array(100_001));
            },
            cancel() {
              canceled += 1;
            },
          }),
          { headers },
        );
      case "/slow":
        await delay(init.signal);
        break;
      case "/slow-body":
        return new Response(
          new ReadableStream({
            cancel() {
              canceled += 1;
            },
          }),
          { headers },
        );
      case "/fetches":
        return new Response(String(fetched), { headers });
      case "/cancellations":
        return new Response(String(canceled), { headers });
    }
  }
  throw new Error("unexpected local fixture request");
};

function delay(signal: AbortSignal): Promise<never> {
  return new Promise((_, reject) => {
    if (signal.aborted) reject(signal.reason);
    else signal.addEventListener("abort", () => reject(signal.reason), { once: true });
  });
}

const worker = createWorker(engine, { ...options, upstream, timeoutMs: 125 });
export default {
  fetch(request: Request) {
    return worker.fetch(request, {
      LINT_LIMITER: {
        async limit({ key }) {
          return { success: key !== "203.0.113.1" && key !== "2001:db8:0:1::/64" };
        },
      },
    });
  },
};
