export async function blockUploads(page, baseURL) {
  const origin = new URL(baseURL).origin;
  const rejected = [];
  await page.context().route("**/*", (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (request.method() !== "GET" || url.origin !== origin || /\/(?:api|wheels)\/|runtime\.json$/.test(url.pathname)) {
      rejected.push(request.url());
      return route.abort();
    }
    return route.continue();
  });
  return rejected;
}
