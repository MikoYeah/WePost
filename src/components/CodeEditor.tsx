import { forwardRef, useEffect, useImperativeHandle, useRef } from 'react';
import { Compartment, EditorState, type Extension } from '@codemirror/state';
import {
  drawSelection,
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
  placeholder as cmPlaceholder,
} from '@codemirror/view';
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
import {
  bracketMatching,
  foldGutter,
  foldKeymap,
  HighlightStyle,
  indentOnInput,
  syntaxHighlighting,
} from '@codemirror/language';
import { json } from '@codemirror/lang-json';
import { javascript } from '@codemirror/lang-javascript';
import { html } from '@codemirror/lang-html';
import { xml } from '@codemirror/lang-xml';
import { highlightSelectionMatches, openSearchPanel, search, searchKeymap } from '@codemirror/search';
import { tags as t } from '@lezer/highlight';

export interface CodeEditorHandle {
  openSearch: () => void;
}

export type CodeLanguage = 'json' | 'javascript' | 'html' | 'xml' | 'text';

interface CodeEditorProps {
  value: string;
  onChange?: (val: string) => void;
  language?: CodeLanguage;
  readOnly?: boolean;
  dark: boolean;
  wordWrap?: boolean;
  placeholder?: string;
  onMetaEnter?: () => void;
}

const lightHighlight = HighlightStyle.define([
  { tag: t.keyword, color: '#7c3aed', fontWeight: '500' },
  { tag: t.propertyName, color: '#18181b', fontWeight: '500' },
  { tag: t.tagName, color: '#0369a1', fontWeight: '500' },
  { tag: t.attributeName, color: '#7c3aed' },
  { tag: t.attributeValue, color: '#0f766e' },
  { tag: t.angleBracket, color: '#71717a' },
  { tag: t.function(t.variableName), color: '#2563eb' },
  { tag: t.string, color: '#0f766e' },
  { tag: t.number, color: '#2563eb' },
  { tag: [t.bool, t.null], color: '#9333ea' },
  { tag: t.punctuation, color: '#71717a' },
  { tag: t.comment, color: '#a1a1aa', fontStyle: 'italic' },
]);

const darkHighlight = HighlightStyle.define([
  { tag: t.keyword, color: '#c4b5fd', fontWeight: '500' },
  { tag: t.propertyName, color: '#f1f3f8', fontWeight: '500' },
  { tag: t.tagName, color: '#7dd3fc', fontWeight: '500' },
  { tag: t.attributeName, color: '#c4b5fd' },
  { tag: t.attributeValue, color: '#6ee7b7' },
  { tag: t.angleBracket, color: '#94a3b8' },
  { tag: t.function(t.variableName), color: '#93c5fd' },
  { tag: t.string, color: '#6ee7b7' },
  { tag: t.number, color: '#93c5fd' },
  { tag: [t.bool, t.null], color: '#d8b4fe' },
  { tag: t.punctuation, color: '#a3a9b8' },
  { tag: t.comment, color: '#8b92a5', fontStyle: 'italic' },
]);

function getLangExtension(language: CodeLanguage): Extension {
  if (language === 'json') return json();
  if (language === 'javascript') return javascript();
  if (language === 'html') return html();
  if (language === 'xml') return xml();
  return [];
}

function buildTheme(dark: boolean) {
  return EditorView.theme(
    {
      '&': {
        backgroundColor: 'transparent',
        color: dark ? '#e4e4e7' : '#18181b',
        height: '100%',
      },
      '.cm-content': {
        caretColor: dark ? '#f4f4f5' : '#141416',
        padding: '10px 0',
      },
      '.cm-cursor, .cm-dropCursor': {
        borderLeftColor: dark ? '#f4f4f5' : '#141416',
        borderLeftWidth: '1.5px',
      },
      '&.cm-focused .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection': {
        backgroundColor: dark ? 'rgba(96, 165, 250, 0.30)' : 'rgba(59, 130, 246, 0.22)',
      },
      '.cm-selectionMatch': {
        backgroundColor: dark ? 'rgba(96, 165, 250, 0.16)' : 'rgba(59, 130, 246, 0.12)',
        borderRadius: '2px',
      },
      '.cm-gutters': {
        backgroundColor: 'transparent',
        color: dark ? '#878ea0' : '#a1a1aa',
        border: 'none',
        paddingLeft: '6px',
        paddingRight: '4px',
      },
      '.cm-activeLine': {
        backgroundColor: dark ? 'rgba(255,255,255,0.045)' : 'rgba(17,17,19,0.025)',
      },
      '.cm-activeLineGutter': {
        backgroundColor: 'transparent',
        color: dark ? '#d0d4e0' : '#52525b',
      },
      '.cm-foldGutter .cm-gutterElement': {
        padding: '0 2px',
        cursor: 'pointer',
        opacity: '0.6',
      },
      '.cm-foldGutter .cm-gutterElement:hover': {
        opacity: '1',
      },
      '.cm-line': {
        position: 'relative',
        paddingLeft: '8px',
        paddingRight: '14px',
      },
      '.cm-matchingBracket': {
        backgroundColor: dark ? 'rgba(255,255,255,0.14)' : 'rgba(17,17,19,0.1)',
        outline: 'none',
        borderRadius: '3px',
      },
      '.cm-searchMatch': {
        backgroundColor: dark ? 'rgba(250,204,21,0.22)' : 'rgba(250,204,21,0.35)',
        borderRadius: '2px',
      },
      '.cm-searchMatch.cm-searchMatch-selected': {
        backgroundColor: dark ? 'rgba(250,204,21,0.45)' : 'rgba(234,179,8,0.55)',
      },
      '.cm-placeholder': {
        position: 'absolute',
        left: '8px',
        top: '0',
        pointerEvents: 'none',
        whiteSpace: 'pre',
        lineHeight: 'inherit',
        color: dark ? '#878ea0' : '#a1a1aa',
      },
    },
    { dark }
  );
}

export const CodeEditor = forwardRef<CodeEditorHandle, CodeEditorProps>(function CodeEditor(
  {
    value,
    onChange,
    language = 'json',
    readOnly = false,
    dark,
    wordWrap = true,
    placeholder = '',
    onMetaEnter,
  },
  ref
) {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);

  useImperativeHandle(ref, () => ({
    openSearch: () => {
      if (viewRef.current) {
        viewRef.current.focus();
        openSearchPanel(viewRef.current);
      }
    },
  }));
  const onChangeRef = useRef(onChange);
  const onMetaEnterRef = useRef(onMetaEnter);
  const themeCompRef = useRef(new Compartment());
  const langCompRef = useRef(new Compartment());
  const wrapCompRef = useRef(new Compartment());
  const readOnlyCompRef = useRef(new Compartment());

  useEffect(() => {
    onChangeRef.current = onChange;
    onMetaEnterRef.current = onMetaEnter;
  }, [onChange, onMetaEnter]);

  useEffect(() => {
    if (!hostRef.current) return;

    const extensions: Extension[] = [
      lineNumbers(),
      drawSelection(),
      foldGutter({
        openText: '▾',
        closedText: '▸',
      }),
      bracketMatching(),
      indentOnInput(),
      highlightSelectionMatches({ wholeWords: true, minSelectionLength: 2 }),
      search({ top: true }),
      history(),
      keymap.of([
        {
          key: 'Mod-Enter',
          run: () => {
            if (onMetaEnterRef.current) {
              onMetaEnterRef.current();
              return true;
            }
            return false;
          },
        },
        indentWithTab,
        ...defaultKeymap,
        ...historyKeymap,
        ...foldKeymap,
        ...searchKeymap,
      ]),
      themeCompRef.current.of([
        buildTheme(dark),
        syntaxHighlighting(dark ? darkHighlight : lightHighlight),
      ]),
      langCompRef.current.of(getLangExtension(language)),
      wrapCompRef.current.of(wordWrap ? EditorView.lineWrapping : []),
      readOnlyCompRef.current.of([
        EditorState.readOnly.of(readOnly),
        EditorView.editable.of(true),
        highlightActiveLine(),
        highlightActiveLineGutter(),
        ...(readOnly ? [EditorView.contentAttributes.of({ 'aria-readonly': 'true' })] : []),
      ]),
      ...(placeholder ? [cmPlaceholder(placeholder)] : []),
      EditorView.updateListener.of((update) => {
        if (update.docChanged && onChangeRef.current) {
          onChangeRef.current(update.state.doc.toString());
        }
      }),
    ];

    const state = EditorState.create({
      doc: value,
      extensions,
    });

    const view = new EditorView({
      state,
      parent: hostRef.current,
    });

    viewRef.current = view;
    return () => {
      view.destroy();
      viewRef.current = null;
    };
    // Mount once; dynamic props reconfigured below
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const current = view.state.doc.toString();
    if (current !== value) {
      view.dispatch({
        changes: { from: 0, to: current.length, insert: value },
      });
    }
  }, [value]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: themeCompRef.current.reconfigure([
        buildTheme(dark),
        syntaxHighlighting(dark ? darkHighlight : lightHighlight),
      ]),
    });
  }, [dark]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: langCompRef.current.reconfigure(getLangExtension(language)),
    });
  }, [language]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: wrapCompRef.current.reconfigure(wordWrap ? EditorView.lineWrapping : []),
    });
  }, [wordWrap]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: readOnlyCompRef.current.reconfigure([
        EditorState.readOnly.of(readOnly),
        EditorView.editable.of(true),
        highlightActiveLine(),
        highlightActiveLineGutter(),
        ...(readOnly ? [EditorView.contentAttributes.of({ 'aria-readonly': 'true' })] : []),
      ]),
    });
  }, [readOnly]);

  return <div ref={hostRef} className="w-full h-full overflow-hidden" />;
});
