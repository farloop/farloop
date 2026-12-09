// Whatever is asked of www.farloop.dev is at farloop.dev, at the same path.
export default {
  fetch(request) {
    const url = new URL(request.url);
    url.hostname = "farloop.dev";
    url.protocol = "https:";
    url.port = "";
    return Response.redirect(url.toString(), 301);
  },
};
