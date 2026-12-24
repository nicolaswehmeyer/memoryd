# Incident of 2 July

Invoices for June were sent twice to eleven customers. A deploy of the ledger restarted the consumer in the middle of a batch, and the batch was processed again from the start.

Tess made the consumer store the id of the last processed event in the same transaction as the invoice. Customers got an apology and a credit note. The error code to look for is `LEDGER_DUP_1042`.
