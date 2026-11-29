export interface paths {
    "/v1/credits/account": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Read current local Demo balance */
        get: operations["readDemoCredits"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/credits/threads/{thread}/turns/{turn}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Read one scoped turn settlement and current account balance
         * @description Native resolves both IDs from an authorized persistent local turn binding. The Host looks up the opaque billing key, including after a chat model/thread change.
         */
        get: operations["readTurnCredits"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
}
export type webhooks = Record<string, never>;
export interface components {
    schemas: {
        CreditLine: {
            meter: string;
            /** Format: int64 */
            quantity: number;
        };
        /** @description open before dispatch, confirm with actual immutable quantities, close only on an observed native terminal. web:<operation UUID> references an authenticated Kimi REST operation. No source payload or monetary amount is accepted. */
        CreditEvent: {
            turn: string;
            /** @enum {string} */
            kind: "start" | "open" | "confirm" | "close" | "waive" | "child_start" | "child_close" | "command_link" | "arm" | "estimate" | "historical_root" | "historical_child";
            operation: string;
            receipt: string;
            version: string;
            lines: components["schemas"]["CreditLine"][];
            /**
             * Format: int64
             * @description Native lifecycle time in epoch milliseconds, or the recovery deadline for a dispatched media request.
             */
            at_ms?: number;
            /** @description Closed policy reason. Normal supplier receipts omit this field. An armed media estimate contains only the request-derived meter and quantity. */
            basis?: string;
            /** @description Host-observed physical operation linked to an originating command, in the same root. */
            related_operation?: string;
            /**
             * Format: int64
             * @description End of a known original historical execution interval, epoch milliseconds.
             */
            until_ms?: number;
        };
        CreditView: {
            /** @enum {string} */
            state: "unmetered" | "pending" | "settled";
            /** Format: int64 */
            points_hundredths: number | null;
            /** Format: int64 */
            balance_hundredths: number;
            /** Format: int64 */
            revision: number;
        };
        CreditQuery: {
            turn: string;
            /** @description Private upgrade reconciliation only. Empty cursor starts the ordered scan of opaque outstanding operation IDs in this Demo scope. Supply an empty turn. */
            pending_after?: string;
        };
        CreditRequest: {
            event?: components["schemas"]["CreditEvent"];
            query?: components["schemas"]["CreditQuery"];
        };
        CreditReply: {
            ok: boolean;
            view?: components["schemas"]["CreditView"];
            /** @description An immutable fact conflicts with a previously accepted receipt. Isolate this turn for reconciliation. */
            review?: boolean;
            pending?: components["schemas"]["CreditPendingOperation"][];
        };
        CreditPendingOperation: {
            turn: string;
            operation: string;
            version?: string;
            closed?: boolean;
        };
    };
    responses: never;
    parameters: never;
    requestBodies: never;
    headers: never;
    pathItems: never;
}
export type $defs = Record<string, never>;
export interface operations {
    readDemoCredits: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Confirmed local Demo snapshot. No credit mutation or supplier dispatch. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CreditView"];
                };
            };
            /** @description Ledger unavailable */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
        };
    };
    readTurnCredits: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                thread: string;
                turn: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Confirmed local Demo snapshot. No credit mutation or supplier dispatch. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CreditView"];
                };
            };
            /** @description Ledger unavailable */
            503: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
        };
    };
}
