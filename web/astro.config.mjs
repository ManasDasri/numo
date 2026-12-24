import { defineConfig } from "astro/config";
import sitemap from "@astrojs/sitemap";

// The site is plain files. ../site holds what the app and its tests share: the web app, the bots'
// pictures and the library.
export default defineConfig({
  site: "https://numobots.vercel.app",
  output: "static",
  publicDir: "../site",
  trailingSlash: "always",
  build: { format: "directory" },
  integrations: [sitemap({ filter: (page) => !page.includes("/app/") })],
});
