import type {
  LensReviewCommentsApi,
  LensReviewDiffApi,
  LensReviewExportModalApi,
  LensReviewLightboxApi,
  LensReviewPreservationApi,
  LensReviewSseApi,
  LensReviewUiApi,
} from '../review/types';

declare global {
  interface MermaidRenderOptions {
    idPrefix?: string;
  }

  interface LensViewerMediaApi {
    bindPlantUmlDiagrams(root?: ParentNode | null): void;
    renderMath(root?: ParentNode | null): void;
    renderMermaid(root?: ParentNode | null, options?: MermaidRenderOptions): void;
    revokeMermaidBlobUrls(root?: ParentNode | null): void;
  }

  interface KatexRenderOptions {
    displayMode?: boolean;
    throwOnError?: boolean;
    trust?: boolean;
    maxSize?: number;
    maxExpand?: number;
    strict?: boolean | 'warn' | 'ignore' | 'error' | ((errorCode: string, errorMsg: string) => string);
  }

  interface KatexApi {
    render(expression: string, element: HTMLElement, options?: KatexRenderOptions): void;
  }

  interface MermaidRenderResult {
    svg: string;
  }

  interface MermaidApi {
    initialize?(config: Readonly<Record<string, unknown>>): void;
    render(id: string, definition: string): Promise<MermaidRenderResult>;
  }

  interface Window {
    katex?: KatexApi;
    mermaid?: MermaidApi;
    LensViewerMedia?: LensViewerMediaApi;
    LensReviewPreservation?: LensReviewPreservationApi;
    LensReviewSse?: LensReviewSseApi;
    LensReviewExportModal?: LensReviewExportModalApi;
    LensReviewComments?: LensReviewCommentsApi;
    LensReviewUi?: LensReviewUiApi;
    LensReviewDiff?: LensReviewDiffApi;
    LensReviewLightbox?: LensReviewLightboxApi;
  }
}

export {};
