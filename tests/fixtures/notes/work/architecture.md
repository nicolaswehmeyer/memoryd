# Architecture of Heron

## Services

There are three services. The planner computes berth assignments, the gateway talks to the browsers and the ledger keeps invoices. They share one Postgres cluster but never each other's tables.

## Messaging

Services exchange events through a queue called `tideline`. Consumers must be idempotent, because a message can arrive twice after a broker restart. The planner publishes `berth.assigned`; the ledger listens and opens an invoice line.

## Deployment

Everything runs on two rented machines in the Saltmere data centre. A release is a container image tagged with the date. Rolling back means starting the previous tag, which takes about four minutes.
