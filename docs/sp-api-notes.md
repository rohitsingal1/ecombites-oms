# SP-API facts this app relies on

Checked against Amazon's developer docs on 2026-12-05. `developer-docs.amazon.com` now redirects
to `developer-docs.amazon`; both work. Re-check these when something breaks; link, don't paste.

| Fact | Value | Source |
|---|---|---|
| Request auth | LWA access token in the `x-amz-access-token` header. No AWS IAM keys, no SigV4. Headers: `host`, `x-amz-access-token`, `x-amz-date`, `user-agent`. | [Connecting to the SP-API](https://developer-docs.amazon.com/sp-api/docs/connecting-to-the-selling-partner-api) |
| LWA token exchange | `POST https://api.amazon.com/auth/o2/token`, form fields `grant_type=refresh_token`, `refresh_token`, `client_id`, `client_secret`. Response has `access_token`, `token_type=bearer`, `expires_in` (3600). | same |
| India endpoint | `https://sellingpartnerapi-eu.amazon.com`, AWS region `eu-west-1` (the "Europe" endpoint covers Amazon.in) | [SP-API endpoints](https://developer-docs.amazon.com/sp-api/docs/sp-api-endpoints) |
| India marketplace ID | `A21TJRUUN4KGV` (country code IN) | [Marketplace IDs](https://developer-docs.amazon.com/sp-api/docs/marketplace-ids) |
| Test call | `GET /sellers/v1/marketplaceParticipations`, default rate 0.016 req/s, burst 15 | [getMarketplaceParticipations](https://developer-docs.amazon.com/sp-api/reference/getmarketplaceparticipations) |
| GST reports | `GST_MTR_B2B`, `GST_MTR_B2C` (can only be **scheduled**, not requested ad hoc), `GST_MTR_STOCK_TRANSFER_REPORT`. All need the **Tax Remittance (Restricted)** role. | [Tax reports](https://developer-docs.amazon.com/sp-api/docs/report-type-values-tax) |
| Restricted data | Restricted reports/PII need a Restricted Data Token from the Tokens API. | [Tokens API](https://developer-docs.amazon.com/sp-api/docs/tokens-api) |
| Private developer | Register as a private developer, register the app with roles, then self-authorise to get a refresh token per account. | [Register as a private developer](https://developer-docs.amazon.com/sp-api/docs/register-as-a-private-developer), [Register your application](https://developer-docs.amazon.com/sp-api/docs/registering-your-application), [Roles](https://developer-docs.amazon.com/sp-api/docs/roles-in-the-selling-partner-api), [Authorize private applications](https://developer-docs.amazon.com/sp-api/docs/self-authorization) |

## Still to confirm (before milestone 5, SP-API sync)

- Whether `getReports?reportTypes=GST_MTR_B2C` returns 403 without the Tax Remittance role. The
  "Test connection" tax-report check assumes it does; if not, the check must be redesigned.
- Exact RDT request shape for report documents (`POST /tokens/2021-03-01/restrictedDataToken`).
- Rate limits for Reports, Finances and Orders operations.
- The Amazon Ads onboarding link (`advertising.amazon.com/API/docs/en-us/guides/onboarding/overview`)
  loads but renders client-side, so its content wasn't checked; confirm it before the Ads milestone.
