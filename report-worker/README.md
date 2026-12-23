# Report worker

Takes problem reports from Slopcast Studio and files them in a private GitHub repository. It runs on Cloudflare Workers, within the free plan.

For each report it writes the whole text to `reports/<day>-<code>-<id>.txt` and opens an issue that links to it. What a sender wrote only stands inside a code block, so it makes no links, images or mentions.

## Limits

| | |
|---|---|
| One sender | 3 an hour, 10 a day |
| Everyone together | 100 a day |
| Size | 512 KB |
| The same report again within a day | answered, not filed twice |

The numbers are in `wrangler.jsonc`. To stop taking reports, set `REPORTS` to `off` there and deploy: Studio then offers to save the report as a file.

No addresses are kept. The limits are counted with a salted hash of the sender's address, which is deleted after a day.

## Set up

Once, with a Cloudflare account and a fine-grained GitHub token for the reports repository only (**Contents** and **Issues**: read and write):

```
npm install
npx wrangler login
npx wrangler deploy
npx wrangler secret put GITHUB_TOKEN
```

The token runs out on the date it was given. Make a new one and run the last line again before then; until that's done, Studio offers to save reports instead.

## Test

`npm test` runs it on this computer with a stand-in for GitHub. Nothing is sent anywhere.
