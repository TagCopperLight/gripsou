import type { TransactionParams, TypeBucket } from "./wire";

export type TransactionFilterQuery = {
  search?: string;
  accountId?: string;
  bucket?: TypeBucket;
  from?: string;
  to?: string;
  categoryIds?: string[];
  tagIds?: string[];
  uncategorized?: boolean;
  needsReview?: boolean;
  includeTransfers?: boolean;
};

export function transactionFilterFields(q: TransactionFilterQuery): TransactionParams {
  const f: TransactionParams = {};
  if (q.search) f.search = q.search;
  if (q.accountId) f.accountId = q.accountId;
  if (q.bucket && q.bucket !== "all") f.bucket = q.bucket;
  if (q.from) f.from = q.from;
  if (q.to) f.to = q.to;
  if (q.categoryIds?.length) f.categoryIds = q.categoryIds.join(",");
  if (q.tagIds?.length) f.tagIds = q.tagIds.join(",");
  if (q.uncategorized) f.uncategorized = true;
  if (q.needsReview) f.needsReview = true;
  if (q.includeTransfers) f.includeTransfers = true;
  return f;
}
