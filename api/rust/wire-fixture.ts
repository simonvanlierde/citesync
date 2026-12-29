import { engine, options } from "./engine";
import type { FetchOne } from "./transport";
import { createWorker } from "./worker";

let canceled = 0;
let fetched = 0;
let leaked = 0;
const GITHUB_TOKEN = "github-test-token-river";
const record = '{"@context":"https://w3id.org/codemeta/3.0","name":"River notebook","madeUpProperty":"example"}';
const cff = "# keep this comment\r\ncff-version: 1.2.0\r\ntitle: River notebook\r\n";
const reference = {
  message: {
    DOI: "10.1234/river",
    title: ["River notebook"],
    author: [
      {
        given: "Ada",
        family: "Example",
        ORCID: "0000-0002-1825-0098",
        role: [{ vocabulary: "other", role: "editor" }],
      },
      {
        given: "Amara",
        family: "Example",
        ORCID: "https://orcid.org/0000-0002-1825-0097",
        role: [
          { vocabulary: "credit", role: "software" },
          { vocabulary: "other", role: "editor" },
        ],
      },
    ],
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
    <author><name>Ada van Example</name></author>
    <author><name>River Observatory</name></author>
    <link rel="alternate" href="https://arxiv.org/abs/2612.01234v3"/>
    <arxiv:primary_category term="cs.DL"/>
  </entry>
</feed>`;
const revision = "a".repeat(40);
// Bodies no provider reader accepts, the last with a message that quotes it. The digit that ends an identifier selects one.
const malformed = ["{bad", "<html>", "[]", 'cff-version: "invalid JSON"'];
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
  const authorization = new Headers(init.headers).get("authorization");
  if (authorization && (url.protocol !== "https:" || url.hostname !== "api.github.com")) leaked += 1;
  const pathname = decodeURIComponent(url.pathname);
  const bad =
    /malformed-(\d)|W900(\d)$/.exec(pathname) ?? /2612\.0000(\d)$/.exec(url.searchParams.get("id_list") ?? "");
  if (bad && url.hostname === "api.crossref.org" && pathname.includes("datacite"))
    return new Response(null, { status: 404 });
  if (
    bad &&
    url.hostname === "raw.githubusercontent.com" &&
    pathname.includes("codemeta-") &&
    pathname.endsWith(".cff")
  )
    return new Response(null, { status: 404 });
  if (bad && !(url.hostname === "api.github.com" && !pathname.includes("commits-")))
    return new Response(malformed[Number(bad[1] ?? bad[2])]);
  if (url.hostname === "api.datacite.org" && pathname.endsWith("2612.04321")) await delay(init.signal);
  if (url.hostname === "api.crossref.org") {
    switch (decodeURIComponent(url.pathname)) {
      case "/works/10.1234/estuary":
      case "/works/10.1234/nowhere":
        return new Response(null, { status: 404 });
      case "/works/10.1234/moved":
        return new Response(null, { status: 308, headers: { location: "https://example.test/unexpected" } });
      case "/works/10.1234/no-authors":
        return Response.json({
          message: { DOI: "10.1234/no-authors", title: ["Unsigned field notes"], type: "journal-article" },
        });
      case "/works/10.1234/river":
      case "/works/10.1234/RIVER":
        return Response.json(reference);
      case "/works/10.1234/garbled":
        return new Response("{not json");
      case "/works/10.1234/overflow":
        return new Response(" ".repeat(4_000_001));
      case "/works/10.1234/dense":
        return new Response(`{"message":[${'{"":0},'.repeat(100_000)}0]}`);
      case "/works/10.1234/slow":
        await delay(init.signal);
        break;
    }
  }
  if (url.hostname === "api.datacite.org" && decodeURIComponent(url.pathname) === "/dois/10.1234/nowhere")
    return new Response(null, { status: 404 });
  if (url.hostname === "api.datacite.org" && decodeURIComponent(url.pathname) === "/dois/10.1234/estuary") {
    const id = (nameIdentifier: string) => [{ nameIdentifierScheme: "ORCID", nameIdentifier }];
    const response = structuredClone(dataset);
    return Response.json({
      data: {
        attributes: {
          ...response.data.attributes,
          creators: [
            { name: "Skipped role", nameType: "Role", nameIdentifiers: id("0000-0002-1825-0097") },
            { ...response.data.attributes.creators[0], nameIdentifiers: id("0000-0001-5109-3700") },
          ],
        },
      },
    });
  }
  if (url.hostname === "api.datacite.org" && decodeURIComponent(url.pathname) === "/dois/10.48550/arXiv.2612.01234")
    return Response.json({
      data: {
        attributes: {
          doi: "10.48550/arXiv.2612.01234",
          creators: [
            { name: "van Example, Ada", givenName: "Ada", familyName: "van Example", nameType: "Personal" },
            { name: "Observatory, River", givenName: "River", familyName: "Observatory", nameType: "Personal" },
            { name: "Other, Another", givenName: "Another", familyName: "Other", nameType: "Personal" },
          ],
        },
      },
    });
  if (url.hostname === "api.openalex.org") {
    const id = url.pathname.split("/")[2];
    if (url.pathname === "/works/W1234/references") {
      return Response.json({
        references: [
          { raw_reference_string: "A notebook about estuaries", raw_doi: "10.1234/estuary", work_id: "W678" },
        ],
      });
    }
    if (/^\/works\/W567[89]\/references$/.test(url.pathname)) return Response.json({ references: [] });
    if (url.pathname === `/works/${id}`) {
      return Response.json({
        id: `https://openalex.org/${id === "W90" ? "W1234" : id}`,
        doi: id === "W5678" || id === "W5679" ? null : "https://doi.org/10.1234/RIVER",
        primary_location:
          id === "W5678" || id === "W5679"
            ? { landing_page_url: `https://arxiv.org/abs/2612.${id === "W5678" ? "01234" : "04321"}v3` }
            : null,
        authorships: [
          {
            author: { id: "https://openalex.org/A1234", orcid: "https://orcid.org/0000-0002-1825-0097" },
            raw_author_name: "Unmatched author evidence",
            contributor_roles: [{ id: "software", display_name: "Software" }],
          },
        ],
      });
    }
  }
  if (
    url.hostname === "api.datacite.org" &&
    decodeURIComponent(url.pathname) === "/dois/10.48550/arXiv.hep-th/9901001"
  ) {
    return Response.json({
      data: {
        attributes: {
          doi: "10.48550/arXiv.hep-th/9901001",
          creators: [{ name: "van Example, Ada", givenName: "Ada", familyName: "van Example" }],
        },
      },
    });
  }
  if (url.hostname === "export.arxiv.org" && url.pathname === "/api/query") {
    const body =
      url.searchParams.get("id_list") === "HEP-TH/9901001v1"
        ? atom.replaceAll("2612.01234v3", "hep-th/9901001v1")
        : atom.replaceAll("2612.01234", url.searchParams.get("id_list") === "2612.04321" ? "2612.04321" : "2612.01234");
    return new Response(body, { headers: { "content-type": "application/atom+xml" } });
  }
  if (url.hostname === "api.github.com" && url.pathname === "/repos/river-lab/limited/commits") {
    if (authorization !== `Bearer ${GITHUB_TOKEN}`) return new Response(null, { status: 403 });
    return Response.json([{ sha: revision }]);
  }
  if (url.hostname === "api.github.com" && url.pathname === "/repos/river-lab/moved/commits") {
    return new Response(null, { status: 302, headers: { location: "https://example.test/codemeta.json" } });
  }
  if (
    url.hostname === "api.github.com" &&
    url.pathname.startsWith("/repos/river-lab/") &&
    url.pathname.endsWith("/commits")
  ) {
    return Response.json([{ sha: revision }]);
  }
  if (url.hostname === "raw.githubusercontent.com") {
    if (url.pathname === `/river-lab/limited/${revision}/CITATION.cff`) return new Response(repoCitation);
    if (url.pathname === `/river-lab/notebook/${revision}/CITATION.cff`) return new Response(repoCitation);
    if (url.pathname === `/river-lab/big/${revision}/CITATION.cff`)
      return new Response(`${repoCitation}abstract: "${"a".repeat(20_000)}"\n`);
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
      case "/lower/citation.cff":
        return new Response(cff, { headers: { "content-type": "application/octet-stream" } });
      case "/big/CITATION.cff":
        return new Response(`cff-version: 1.2.0\nabstract: "${"a".repeat(20_000)}"\n`, {
          headers: { "content-type": "application/yaml" },
        });
      case "/keys.json":
        return new Response(
          `{"@context":"https://w3id.org/codemeta/3.0",${Array.from({ length: 3300 }, (_, i) => `"my${i}":0`).join(",")}}`,
          { headers },
        );
      case "/bad.json":
        return new Response(new Uint8Array([0x61, 0xff]), { headers });
      case "/pom.xml":
        return new Response("<project><modelVersion>4.0.0</modelVersion></project>", {
          headers: { "content-type": "application/xml" },
        });
      case "/redirect":
        return new Response(null, { status: 302, headers: { location: "/codemeta.json" } });
      case "/redirect-http":
        return new Response(null, { status: 302, headers: { location: "http://example.test/codemeta.json" } });
      case "/redirect-port":
        return new Response(null, { status: 307, headers: { location: "//example.test:444/codemeta.json" } });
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
      case "/leaks":
        return new Response(String(leaked), { headers });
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
      // A test opts out of the secret to show the Worker runs without it.
      ...(request.headers.has("x-test-no-github-token") ? {} : { GITHUB_TOKEN }),
      LINT_LIMITER: {
        async limit({ key }) {
          return { success: key !== "203.0.113.1" && key !== "2001:db8:0:1::/64" };
        },
      },
    });
  },
};
