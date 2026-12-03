export async function blockUploads(page, baseURL) {
  const origin = new URL(baseURL).origin;
  const rejected = [];
  await page.context().route("**/*", (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.protocol === "blob:" && url.origin === origin) return route.continue();
    const staticPath =
      /^(?:\/|\/(?:favicon\.svg|logo\.svg|og\.png)|\/assets\/[a-f0-9]{16}\/[a-zA-Z0-9_./-]+)$/.test(url.pathname) &&
      !/\/wheels\/|runtime\.json$/.test(url.pathname);
    if (request.method() !== "GET" || url.origin !== origin || url.search || !staticPath) {
      rejected.push(request.url());
      return route.abort();
    }
    return route.continue();
  });
  return rejected;
}
