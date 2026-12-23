# Checking the web app

A stand-in for the Messages API plays a fixed job: Numo hands it to Receipts, which lists the
folder, reads march.csv and asks before saving summary.txt. The check drives the real page in
Chromium, approves the save, and confirms the file and the reply.

```sh
npm install playwright-core            # in a scratch folder
python3 -m http.server 8767 -d site &   # the site
node scripts/web-check/mock.mjs /tmp/requests.json &
node scripts/web-check/drive.mjs /tmp   # prints the saved file and any page errors
```

`/tmp/requests.json` records every request the page sent, to check models, effort and headers.
`drive.mjs` expects Playwright's headless Chromium in its default cache folder.
