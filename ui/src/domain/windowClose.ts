export interface CloseRequest {
  generation: number;
  activeCount: number;
}

export interface WindowClosePort {
  subscribe(onRequest: (request: CloseRequest) => void): () => void;
  ack(generation: number): Promise<void>;
  confirm(generation: number): Promise<void>;
  cancel(generation: number): Promise<void>;
}
