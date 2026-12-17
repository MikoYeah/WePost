import React from 'react';

function renderInlineMarkdown(text: string): React.ReactNode {
  // Match inline code (`...`) or bold (**...**)
  const tokens = text.split(/(`[^`]+`|\*\*[^*]+\*\*)/g);
  return tokens.map((tok, i) => {
    if (tok.startsWith('`') && tok.endsWith('`') && tok.length >= 2) {
      return (
        <code
          key={i}
          className="px-1.5 py-0.5 rounded-[4px] font-mono-code text-[11.5px] text-[var(--text-primary)] break-words [overflow-wrap:anywhere]"
          style={{ backgroundColor: 'var(--surface-subtle)' }}
        >
          {tok.slice(1, -1)}
        </code>
      );
    }
    if (tok.startsWith('**') && tok.endsWith('**') && tok.length >= 4) {
      return (
        <strong key={i} className="font-semibold text-[var(--text-primary)]">
          {tok.slice(2, -2)}
        </strong>
      );
    }
    return <span key={i}>{tok}</span>;
  });
}

export function renderSimpleMarkdown(md: string): React.ReactNode {
  const lines = md.split('\n');
  const blocks: React.ReactNode[] = [];
  let inCodeBlock = false;
  let codeLines: string[] = [];

  for (let idx = 0; idx < lines.length; idx++) {
    const raw = lines[idx];
    const trimmed = raw.trim();

    if (trimmed.startsWith('```')) {
      if (inCodeBlock) {
        blocks.push(
          <pre
            key={`code-${idx}`}
            className="p-2.5 rounded-[6px] border font-mono-code text-[11.5px] leading-relaxed text-[var(--text-primary)] overflow-x-auto"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--surface-subtle)',
            }}
          >
            {codeLines.join('\n')}
          </pre>
        );
        codeLines = [];
        inCodeBlock = false;
      } else {
        inCodeBlock = true;
      }
      continue;
    }

    if (inCodeBlock) {
      codeLines.push(raw);
      continue;
    }

    if (!trimmed) {
      blocks.push(<div key={idx} className="h-1" />);
    } else if (trimmed.startsWith('### ')) {
      blocks.push(
        <h3 key={idx} className="text-[13px] font-semibold text-[var(--text-primary)] pt-1.5">
          {renderInlineMarkdown(trimmed.slice(4))}
        </h3>
      );
    } else if (trimmed.startsWith('## ')) {
      blocks.push(
        <h2
          key={idx}
          className="text-[14.5px] font-semibold text-[var(--text-primary)] pt-1 pb-1 border-b"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          {renderInlineMarkdown(trimmed.slice(3))}
        </h2>
      );
    } else if (trimmed.startsWith('# ')) {
      blocks.push(
        <h1
          key={idx}
          className="text-[16px] font-semibold tracking-tight text-[var(--text-primary)] pb-1.5 border-b"
          style={{ borderColor: 'var(--border-hairline)' }}
        >
          {renderInlineMarkdown(trimmed.slice(2))}
        </h1>
      );
    } else if (trimmed.startsWith('- ') || trimmed.startsWith('* ')) {
      blocks.push(
        <div key={idx} className="flex items-start gap-2 pl-1.5">
          <span className="mt-[7px] w-1 h-1 rounded-full bg-[var(--text-muted)] shrink-0" />
          <div className="min-w-0 flex-1 text-[var(--text-secondary)]">
            {renderInlineMarkdown(trimmed.slice(2))}
          </div>
        </div>
      );
    } else {
      blocks.push(
        <p key={idx} className="text-[var(--text-secondary)] break-words">
          {renderInlineMarkdown(raw)}
        </p>
      );
    }
  }

  if (inCodeBlock && codeLines.length > 0) {
    blocks.push(
      <pre
        key="code-tail"
        className="p-2.5 rounded-[6px] border font-mono-code text-[11.5px] leading-relaxed text-[var(--text-primary)] overflow-x-auto"
        style={{
          borderColor: 'var(--border-hairline)',
          backgroundColor: 'var(--surface-subtle)',
        }}
      >
        {codeLines.join('\n')}
      </pre>
    );
  }

  return (
    <div className="space-y-1.5 text-[12.5px] leading-relaxed text-[var(--text-primary)] select-text">
      {blocks}
    </div>
  );
}
