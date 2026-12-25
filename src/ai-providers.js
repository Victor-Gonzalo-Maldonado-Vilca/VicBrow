'use strict';
// Traduce entre el agente y el formato de cada API. Todos los adaptadores ofrecen:
//   user(history, text)            añade un mensaje del usuario
//   results(history, results)      añade resultados de herramientas [{ id, name, output, failed }]
//   body(history, options)         cuerpo de la petición en streaming
//   reader(onText)                 { event(e), end() -> { items, calls, notice } }
//   commit(history, items)         añade la respuesta del modelo
// El historial solo crece: Claude y GPT invalidan el razonamiento previo si se edita.

const MAX_OUTPUT = 32000;

const parseArgs = (text) => {
  try {
    const args = JSON.parse(text || '{}');
    return args && typeof args === 'object' && !Array.isArray(args) ? args : null;
  } catch {
    return null;
  }
};

const claude = {
  name: 'Claude',
  keyUrl: 'https://platform.claude.com/settings/keys',
  models: [
    ['claude-opus-5-6', 'Claude Opus 5.6'],
    ['claude-sonnet-5-6', 'Claude Sonnet 5.6'],
    ['claude-haiku-5-5', 'Claude Haiku 5.5'],
  ],
  user: (history, text) => history.push({ role: 'user', content: [{ type: 'text', text }] }),
  results: (history, results) =>
    history.push({
      role: 'user',
      content: results.map((r) => ({ type: 'tool_result', tool_use_id: r.id, content: r.output, is_error: r.failed })),
    }),
  body: (messages, { model, system, tools }) => ({
    model,
    max_tokens: MAX_OUTPUT,
    stream: true,
    system,
    tools: tools.map((t) => ({ name: t.name, description: t.description, input_schema: t.parameters })),
    messages,
    output_config: { effort: 'medium' },
    cache_control: { type: 'ephemeral' },
    // Si un filtro de seguridad rechaza la petición, responde el modelo alternativo recomendado.
    ...(model.includes('haiku') ? {} : { fallbacks: 'default' }),
  }),
  reader(onText) {
    const blocks = [];
    const json = [];
    let stop = null;
    return {
      event(e) {
        if (e.type === 'error') throw new Error(e.error?.message || 'Error del proveedor');
        if (e.type === 'content_block_start') {
          blocks[e.index] = structuredClone(e.content_block);
          json[e.index] = '';
          if (e.content_block.text) onText(e.content_block.text);
        } else if (e.type === 'content_block_delta') {
          const block = blocks[e.index];
          const d = e.delta;
          if (d.type === 'text_delta') {
            block.text += d.text;
            onText(d.text);
          } else if (d.type === 'input_json_delta') json[e.index] += d.partial_json;
          else if (d.type === 'thinking_delta') block.thinking = (block.thinking ?? '') + (d.thinking ?? '');
          else if (d.type === 'signature_delta') block.signature = d.signature;
        } else if (e.type === 'message_delta') stop = e.delta.stop_reason ?? stop;
      },
      end() {
        if (stop === null) throw new Error('La respuesta se cortó antes de terminar');
        if (stop === 'refusal') return { items: [], calls: [], notice: 'El modelo ha rechazado responder a esta petición.' };
        // Tras un cambio de modelo a mitad de respuesta, lo anterior solo se conserva como texto.
        const switched = blocks.findLastIndex((b) => b?.type === 'fallback');
        const items = [];
        const calls = [];
        blocks.forEach((block, i) => {
          if (!block || (i < switched && block.type !== 'text' && block.type !== 'fallback')) return;
          if (block.type === 'text' && !block.text) return;
          if (block.type === 'tool_use') {
            if (stop !== 'tool_use') return;
            const args = parseArgs(json[i]);
            block.input = args ?? {};
            calls.push({ id: block.id, name: block.name, args });
          }
          items.push(block);
        });
        return { items, calls, notice: stop === 'max_tokens' ? 'La respuesta alcanzó el límite de longitud.' : '' };
      },
    };
  },
  commit: (history, items) => history.push({ role: 'assistant', content: items }),
};

const openai = {
  name: 'GPT',
  keyUrl: 'https://platform.openai.com/api-keys',
  models: [
    ['gpt-6.2-sol', 'GPT-6.2 Sol'],
    ['gpt-6.3-astra', 'GPT-6.3 Astra'],
    ['gpt-6.1-terra', 'GPT-6.1 Terra'],
    ['gpt-6-luna', 'GPT-6 Luna'],
  ],
  user: (history, text) => history.push({ role: 'user', content: text }),
  results: (history, results) =>
    history.push(...results.map((r) => ({ type: 'function_call_output', call_id: r.id, output: r.output }))),
  body: (input, { model, system, tools }) => ({
    model,
    instructions: system,
    input,
    tools: tools.map((t) => ({ type: 'function', name: t.name, description: t.description, parameters: t.parameters, strict: false })),
    max_output_tokens: MAX_OUTPUT,
    stream: true,
    // Sin guardar la conversación en OpenAI: el razonamiento viaja cifrado en el historial.
    store: false,
  }),
  reader(onText) {
    const done = [];
    let response = null;
    return {
      event(e) {
        if (e.type === 'error') throw new Error(e.message || e.error?.message || 'Error del proveedor');
        if (e.type === 'response.failed') throw new Error(e.response?.error?.message || 'La respuesta falló');
        if (e.type === 'response.output_text.delta' || e.type === 'response.refusal.delta') onText(e.delta);
        else if (e.type === 'response.output_item.done') done[e.output_index] = e.item;
        else if (e.type === 'response.completed' || e.type === 'response.incomplete') response = e.response;
      },
      end() {
        if (!response) throw new Error('La respuesta se cortó antes de terminar');
        const complete = response.status !== 'incomplete';
        const output = response.output?.length ? response.output : done.filter(Boolean);
        // Una respuesta incompleta puede traer llamadas o razonamiento a medias.
        const items = complete ? output : output.filter((i) => i.type === 'message');
        const calls = items
          .filter((i) => i.type === 'function_call')
          .map((i) => ({ id: i.call_id, name: i.name, args: parseArgs(i.arguments) }));
        return { items, calls, notice: complete ? '' : 'La respuesta quedó incompleta.' };
      },
    };
  },
  commit: (history, items) => history.push(...items),
};

const gemini = {
  name: 'Gemini',
  keyUrl: 'https://aistudio.google.com/apikey',
  models: [
    ['gemini-4-carbon', 'Gemini 4 Carbon'],
    ['gemini-4-neon', 'Gemini 4 Neon'],
    ['gemini-helium', 'Gemini Helium'],
    ['gemini-3.8-flash', 'Gemini 3.8 Flash'],
  ],
  user: (history, text) => history.push({ role: 'user', parts: [{ text }] }),
  results: (history, results) =>
    history.push({
      role: 'user',
      parts: results.map((r) => ({
        functionResponse: { ...(r.nativeId && { id: r.nativeId }), name: r.name, response: { [r.failed ? 'error' : 'result']: r.output } },
      })),
    }),
  body: (contents, { system, tools }) => ({
    systemInstruction: { parts: [{ text: system }] },
    contents,
    tools: [
      {
        functionDeclarations: tools.map(({ name, description, parameters }) => ({
          name,
          description,
          // Gemini no admite un objeto de parámetros vacío.
          ...(Object.keys(parameters.properties).length && { parameters }),
        })),
      },
    ],
    // Sin indicarlo, Gemini razona a nivel medio o alto y tarda en contestar hasta un saludo.
    generationConfig: { maxOutputTokens: MAX_OUTPUT, thinkingConfig: { thinkingLevel: 'low' } },
  }),
  reader(onText) {
    const parts = [];
    let reason = null;
    return {
      event(e) {
        if (e.error) throw new Error(e.error.message || 'Error del proveedor');
        if (e.promptFeedback?.blockReason) reason = 'SAFETY';
        const candidate = e.candidates?.[0];
        for (const part of candidate?.content?.parts ?? []) {
          if (part.text && !part.thought) onText(part.text);
          const last = parts.at(-1);
          const plain = (p) => p && typeof p.text === 'string' && !p.thoughtSignature;
          // Se unen los trozos de texto, pero las firmas se quedan en su parte original.
          if (plain(last) && plain(part) && !!last.thought === !!part.thought) last.text += part.text;
          else parts.push(structuredClone(part));
        }
        reason = candidate?.finishReason ?? reason;
      },
      end() {
        if (reason === null) throw new Error('La respuesta se cortó antes de terminar');
        if (reason !== 'STOP') {
          const notice = reason === 'MAX_TOKENS' ? 'La respuesta alcanzó el límite de longitud.' : `Gemini detuvo la respuesta (${reason}).`;
          return { items: parts.filter((p) => p.text), calls: [], notice };
        }
        const calls = parts
          .filter((p) => p.functionCall)
          .map(({ functionCall: c }, i) => ({ id: c.id ?? String(i), nativeId: c.id, name: c.name, args: c.args ?? {} }));
        return { items: parts, calls, notice: '' };
      },
    };
  },
  commit: (history, parts) => history.push({ role: 'model', parts }),
};

const AI_PROVIDERS = { gemini, claude, openai };
